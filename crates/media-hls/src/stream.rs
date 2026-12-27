//! Shared in-flight streaming segment buffer for progressive HTTP pass-through.
//!
//! One upstream producer appends chunks into [`StreamingSegment`] while any
//! number of concurrent [`StreamReader`] consumers drain available chunks and
//! await [`tokio::sync::Notify`] without polling.

use std::sync::Arc;

use anyhow::{Result, bail};
use parking_lot::Mutex;
use tokio::sync::Notify;

#[derive(Debug, Clone, PartialEq, Eq)]
enum StreamState {
    Active,
    Done,
    Failed(String),
}

/// Shared zero-copy payload for a cached or completed HLS segment.
///
/// Upstream downloads retain their received `Arc<[u8]>` chunks directly
/// instead of allocating and copying into a second contiguous `Vec<u8>` and a
/// third `Arc<[u8]>`, cutting peak per-segment RAM from ~3x to 1x. Disk reads
/// store a single `Arc<Vec<u8>>` with zero extra copies.
#[derive(Debug, Clone)]
pub(crate) enum SegmentPayload {
    Contiguous(Arc<Vec<u8>>),
    Chunked {
        chunks: Arc<[Arc<[u8]>]>,
        len: usize,
    },
}

impl SegmentPayload {
    pub(crate) fn from_vec(bytes: Vec<u8>) -> Self {
        Self::Contiguous(Arc::new(bytes))
    }

    pub(crate) fn from_chunks(chunks: &[Arc<[u8]>], total_bytes: usize) -> Self {
        Self::Chunked {
            chunks: Arc::from(chunks),
            len: total_bytes,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_slice(bytes: &[u8]) -> Self {
        Self::from_vec(bytes.to_vec())
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Contiguous(buf) => buf.len(),
            Self::Chunked { len, .. } => *len,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Invoke `f` for each contiguous byte slice in order.
    pub(crate) fn try_for_each_slice<E>(
        &self,
        mut f: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        match self {
            Self::Contiguous(buf) => {
                if !buf.is_empty() {
                    f(buf)?;
                }
            }
            Self::Chunked { chunks, .. } => {
                for chunk in chunks.iter() {
                    if !chunk.is_empty() {
                        f(chunk)?;
                    }
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len());
        let _ = self.try_for_each_slice::<std::convert::Infallible>(|slice| {
            out.extend_from_slice(slice);
            Ok(())
        });
        out
    }
}

struct StreamingBuf {
    headers_ready: bool,
    content_length: Option<u64>,
    chunks: Vec<Arc<[u8]>>,
    total_bytes: usize,
    completed: Option<SegmentPayload>,
    state: StreamState,
    cacheable: bool,
    persist_lead: bool,
    active_readers: usize,
}

/// Shared in-flight upstream download that tees arriving chunks to every
/// concurrent reader progressively without polling.
pub(crate) struct StreamingSegment {
    inner: Mutex<StreamingBuf>,
    notify: Notify,
}

impl StreamingSegment {
    pub(crate) fn new(cacheable: bool, persist_lead: bool) -> Self {
        Self {
            inner: Mutex::new(StreamingBuf {
                headers_ready: false,
                content_length: None,
                chunks: Vec::new(),
                total_bytes: 0,
                completed: None,
                state: StreamState::Active,
                cacheable,
                persist_lead,
                active_readers: 1,
            }),
            notify: Notify::new(),
        }
    }

    pub(crate) fn attach_reader(
        self: &Arc<Self>,
        cacheable: bool,
        persist_lead: bool,
    ) -> StreamReader {
        {
            let mut guard = self.inner.lock();
            if cacheable {
                guard.cacheable = true;
            }
            if persist_lead {
                guard.persist_lead = true;
            }
            guard.active_readers += 1;
        }
        StreamReader::new(Arc::clone(self))
    }

    pub(crate) fn is_still_needed(&self) -> bool {
        let guard = self.inner.lock();
        guard.persist_lead || guard.active_readers > 0
    }

    pub(crate) fn set_headers(&self, content_length: Option<u64>) {
        {
            let mut guard = self.inner.lock();
            guard.content_length = content_length;
            guard.headers_ready = true;
        }
        self.notify.notify_waiters();
    }

    pub(crate) fn push_chunk(&self, chunk: Arc<[u8]>, total_bytes: usize) {
        {
            let mut guard = self.inner.lock();
            guard.chunks.push(chunk);
            guard.total_bytes = total_bytes;
        }
        self.notify.notify_waiters();
    }

    /// Build a zero-copy [`SegmentPayload`] sharing the already-buffered chunks.
    pub(crate) fn build_payload(&self) -> SegmentPayload {
        let guard = self.inner.lock();
        SegmentPayload::from_chunks(&guard.chunks, guard.total_bytes)
    }

    /// Return `(cacheable, persist_lead)` while the caller holds
    /// `ProxyState::in_flight` so no concurrent `attach_reader` can mutate them.
    pub(crate) fn completion_flags(&self) -> (bool, bool) {
        let guard = self.inner.lock();
        (guard.cacheable, guard.persist_lead)
    }

    /// Mark the stream complete. Caller must populate `ProxyState::cache` and
    /// remove the entry from `ProxyState::in_flight` first, then invoke
    /// [`Self::notify_waiters`] after releasing outer locks.
    pub(crate) fn mark_done(&self, full: SegmentPayload) {
        let mut guard = self.inner.lock();
        guard.completed = Some(full);
        guard.state = StreamState::Done;
    }

    /// Mark the stream failed if still active.
    /// Caller must invoke [`Self::notify_waiters`] after releasing outer locks.
    pub(crate) fn mark_failed_if_active(&self, err: String) {
        let mut guard = self.inner.lock();
        if guard.state == StreamState::Active {
            guard.state = StreamState::Failed(err);
        }
    }

    /// Mark abandoned if no readers remain and `persist_lead` is false.
    /// Returns `true` when marked abandoned.
    pub(crate) fn mark_abandoned_if_unused(&self) -> bool {
        let mut guard = self.inner.lock();
        if guard.persist_lead || guard.active_readers > 0 {
            return false;
        }
        guard.state = StreamState::Failed("abandoned by all readers".to_string());
        true
    }

    pub(crate) fn notify_waiters(&self) {
        self.notify.notify_waiters();
    }
}

/// RAII cursor over a [`StreamingSegment`]; decrements `active_readers` on drop.
pub(crate) struct StreamReader {
    seg: Arc<StreamingSegment>,
    next_chunk: usize,
}

impl StreamReader {
    pub(crate) fn new(seg: Arc<StreamingSegment>) -> Self {
        Self { seg, next_chunk: 0 }
    }

    pub(crate) async fn wait_headers(&self) -> Result<Option<u64>> {
        loop {
            let notified = self.seg.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let guard = self.seg.inner.lock();
                if guard.headers_ready {
                    return Ok(guard.content_length);
                }
                match &guard.state {
                    StreamState::Active => {}
                    StreamState::Done => return Ok(guard.content_length),
                    StreamState::Failed(err) => bail!("{err}"),
                }
            }
            notified.await;
        }
    }

    pub(crate) async fn next_chunks(&mut self, out: &mut Vec<Arc<[u8]>>) -> Result<bool> {
        out.clear();
        loop {
            let notified = self.seg.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let guard = self.seg.inner.lock();
                if let StreamState::Failed(err) = &guard.state {
                    bail!("{err}");
                }
                if self.next_chunk < guard.chunks.len() {
                    for chunk in guard.chunks.iter().skip(self.next_chunk) {
                        out.push(Arc::clone(chunk));
                    }
                    self.next_chunk = guard.chunks.len();
                    return Ok(true);
                }
                if guard.state == StreamState::Done {
                    return Ok(false);
                }
            }
            notified.await;
        }
    }

    pub(crate) async fn wait_complete(self) -> Result<SegmentPayload> {
        loop {
            let notified = self.seg.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let guard = self.seg.inner.lock();
                match &guard.state {
                    StreamState::Active => {}
                    StreamState::Done => {
                        if let Some(full) = &guard.completed {
                            return Ok(full.clone());
                        }
                        bail!("completed segment missing payload");
                    }
                    StreamState::Failed(err) => bail!("{err}"),
                }
            }
            notified.await;
        }
    }
}

impl Drop for StreamReader {
    fn drop(&mut self) {
        let mut guard = self.seg.inner.lock();
        guard.active_readers = guard.active_readers.saturating_sub(1);
    }
}
