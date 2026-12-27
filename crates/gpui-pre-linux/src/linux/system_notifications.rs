//! System notifications on Linux: `org.freedesktop.portal.Notification` via
//! `ashpd` inside sandboxed/Flatpak sessions, and `org.freedesktop.Notifications`
//! via `notify-rust` on native desktops.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gpui::{
    BackgroundExecutor, ForegroundExecutor, SharedString, SystemNotification,
    SystemNotificationResponse, SystemNotificationStyle, Task,
};

/// The XDG action key invoked when the user activates the notification body
/// rather than a specific action button.
const DEFAULT_ACTION: &str = "default";

type ResponseCallback = Rc<RefCell<Option<Box<dyn FnMut(SystemNotificationResponse)>>>>;

/// The notifications on screen or in the server's history, by tag. A tag
/// posted again closes its older notification and shows a new one: passing
/// the old id as `replaces_id` instead would, on KDE Plasma, update a
/// notification whose popup already timed out in its history without showing
/// anything. Each post bumps the tag's generation, so a listener that hears
/// its notification close after the tag moved on leaves the newer entry be.
struct LiveTags<H>(Mutex<HashMap<SharedString, LiveTag<H>>>);

struct LiveTag<H> {
    generation: u64,
    handle: Option<Arc<H>>,
}

impl<H> Default for LiveTags<H> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<H> LiveTags<H> {
    /// Start a post of `tag`: its generation, and the notification to close.
    fn post(&self, tag: &SharedString) -> (u64, Option<Arc<H>>) {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = live.entry(tag.clone()).or_insert(LiveTag {
            generation: 0,
            handle: None,
        });
        entry.generation = entry.generation.wrapping_add(1);
        (entry.generation, entry.handle.take())
    }

    /// Record `handle` if `generation` is still the latest post for `tag`.
    /// Returns `false` when a newer post or dismissal already superseded it,
    /// telling the caller to close `handle` immediately.
    fn shown(&self, tag: &SharedString, generation: u64, handle: Arc<H>) -> bool {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = live.get_mut(tag).filter(|e| e.generation == generation) {
            entry.handle = Some(handle);
            true
        } else {
            false
        }
    }

    fn is_current(&self, tag: &SharedString, generation: u64) -> bool {
        let live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        live.get(tag).is_some_and(|e| e.generation == generation)
    }

    fn closed(&self, tag: &SharedString, generation: u64) {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if live.get(tag).is_some_and(|e| e.generation == generation) {
            live.remove(tag);
        }
    }

    /// Remove `tag` and return its live handle, if already shown. Any in-flight
    /// post for `tag` will see `shown` return `false` and close itself.
    fn dismiss(&self, tag: &str) -> Option<Arc<H>> {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        live.remove(tag).and_then(|e| e.handle)
    }
}

pub(crate) struct SystemNotificationState {
    response_sender: mpsc::UnboundedSender<SystemNotificationResponse>,
    response_receiver: Option<mpsc::UnboundedReceiver<SystemNotificationResponse>>,
    callback: ResponseCallback,
    live: Arc<LiveTags<notify_rust::NotificationHandle>>,
    #[cfg(feature = "ashpd")]
    portal: portal::PortalState,
    _response_task: Option<Task<()>>,
}

impl SystemNotificationState {
    pub(crate) fn new() -> Self {
        let (response_sender, response_receiver) = mpsc::unbounded();
        Self {
            response_sender,
            response_receiver: Some(response_receiver),
            callback: Rc::new(RefCell::new(None)),
            live: Arc::default(),
            #[cfg(feature = "ashpd")]
            portal: portal::PortalState::new(),
            _response_task: None,
        }
    }

    pub(crate) fn show(
        &self,
        executor: &BackgroundExecutor,
        app_identifier: Option<&str>,
        app_name: Option<&str>,
        notification: SystemNotification,
        style: &SystemNotificationStyle,
    ) {
        #[cfg(feature = "ashpd")]
        if portal::use_portal() {
            self.portal.show(
                executor,
                self.response_sender.clone(),
                notification,
                style.clone(),
            );
            return;
        }

        let (mut built, action_ids) =
            build_notification(app_identifier, app_name, &notification, style);

        let sender = self.response_sender.clone();
        let tag = notification.tag.clone();
        let live = self.live.clone();
        let (generation, replaces) = live.post(&tag);
        // Closing, showing, and waiting for actions run asynchronously over
        // zbus (`async-io`) on GPUI's background executor so notifications
        // sitting in history hold zero OS threads.
        executor
            .spawn(async move {
                if let Some(older) = replaces {
                    older.close_async().await;
                }
                if !live.is_current(&tag, generation) {
                    return;
                }
                if server_reads_markup().await
                    && let Cow::Owned(escaped) = escape_markup(&built.body)
                {
                    built.body = escaped;
                }
                let handle = match built.show_async().await {
                    Ok(handle) => Arc::new(handle),
                    Err(error) => {
                        live.closed(&tag, generation);
                        log::warn!("failed to show system notification: {error}");
                        return;
                    }
                };
                if !live.shown(&tag, generation, handle.clone()) {
                    handle.close_async().await;
                    return;
                }
                handle
                    .wait_for_action_async(|response| {
                        if !live.is_current(&tag, generation) {
                            return;
                        }
                        let transport_id = match response {
                            notify_rust::NotificationResponse::Default => DEFAULT_ACTION,
                            notify_rust::NotificationResponse::Action(id) => id.as_str(),
                            _ => return,
                        };
                        let Some(action_id) = response_action_id(transport_id, &action_ids) else {
                            log::warn!(
                                "system notification returned unknown action {transport_id:?}"
                            );
                            return;
                        };
                        sender
                            .unbounded_send(SystemNotificationResponse {
                                tag: tag.clone(),
                                action_id,
                            })
                            .ok();
                    })
                    .await;
                live.closed(&tag, generation);
            })
            .detach();
    }

    pub(crate) fn dismiss(&self, executor: &BackgroundExecutor, tag: &str) {
        #[cfg(feature = "ashpd")]
        if portal::use_portal() {
            self.portal.dismiss(executor, tag);
            return;
        }

        if let Some(handle) = self.live.dismiss(tag) {
            executor
                .spawn(async move {
                    handle.close_async().await;
                })
                .detach();
        }
    }

    pub(crate) fn on_response(
        &mut self,
        executor: &ForegroundExecutor,
        callback: Box<dyn FnMut(SystemNotificationResponse)>,
    ) {
        *self.callback.borrow_mut() = Some(callback);

        // Responses arrive from per-notification threads; this task hands
        // them to the registered callback on the main thread.
        if let Some(mut receiver) = self.response_receiver.take() {
            let callback = self.callback.clone();
            self._response_task = Some(executor.spawn(async move {
                while let Some(response) = receiver.next().await {
                    // Take the callback out for the call: it may re-enter the
                    // platform or replace itself.
                    let taken = callback.borrow_mut().take();
                    if let Some(mut taken) = taken {
                        taken(response);
                        callback.borrow_mut().get_or_insert(taken);
                    }
                }
            }));
        }
    }
}

/// Run a one-shot blocking I/O call on a short-lived thread that exits
/// immediately on completion instead of touching `smol::unblock` (`blocking`
/// 1.7.0 keeps spawned pool threads alive forever waking every 500 ms).
async fn spawn_oneshot_io<T: Send + 'static>(
    name: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = oneshot::channel();
    if std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .is_err()
    {
        return None;
    }
    rx.await.ok()
}

/// Whether the notification server reads markup in bodies (`body-markup`).
/// Bodies are plain text, so on such a server `&`, `<` and `>` (a game called
/// "Ratchet & Clank", an error naming `<path>`) are escaped to show as
/// written. Asked once; a failed query is asked again next time.
async fn server_reads_markup() -> bool {
    static READS_MARKUP: OnceLock<bool> = OnceLock::new();
    if let Some(known) = READS_MARKUP.get() {
        return *known;
    }
    match spawn_oneshot_io("gpui-notify-caps", notify_rust::get_capabilities).await {
        Some(Ok(caps)) => *READS_MARKUP.get_or_init(|| caps.iter().any(|c| c == "body-markup")),
        Some(Err(error)) => {
            log::warn!("failed to read notification server capabilities: {error}");
            true
        }
        None => {
            log::warn!("failed to spawn notification capability probe thread");
            true
        }
    }
}

/// `text` with the characters notification markup reads escaped.
fn escape_markup(text: &str) -> Cow<'_, str> {
    if !text.contains(['&', '<', '>']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

fn build_notification(
    app_identifier: Option<&str>,
    app_name: Option<&str>,
    notification: &SystemNotification,
    style: &SystemNotificationStyle,
) -> (notify_rust::Notification, HashMap<String, SharedString>) {
    let mut builder = notify_rust::Notification::new();
    if let Some(app_name) = app_name {
        builder.appname(app_name);
    }
    if let Some(desktop_id) = app_identifier
        .map(str::trim)
        .map(|id| id.strip_suffix(".desktop").unwrap_or(id))
        .filter(|id| !id.is_empty())
    {
        builder
            .icon(desktop_id)
            .hint(notify_rust::Hint::DesktopEntry(desktop_id.to_owned()));
    }
    // `image-path` sits beside the app icon: servers keep the icon named by
    // the desktop entry in the header.
    if let Some(image) = style.image.as_deref().and_then(|p| p.to_str()) {
        builder.image_path(image);
    }
    if let Some(category) = &style.category {
        builder.hint(notify_rust::Hint::Category(category.to_string()));
    }
    if let Some(timeout) = style.timeout {
        builder.timeout(if timeout.is_zero() {
            notify_rust::Timeout::Never
        } else {
            notify_rust::Timeout::Milliseconds(
                u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX),
            )
        });
    }
    builder.urgency(if style.low_priority {
        notify_rust::Urgency::Low
    } else {
        notify_rust::Urgency::Normal
    });
    builder
        .summary(&notification.title)
        .body(&notification.body)
        .action(DEFAULT_ACTION, DEFAULT_ACTION);
    let mut action_ids = HashMap::new();
    for (index, action) in notification.actions.iter().enumerate() {
        let transport_id = format!("gpui-action-{index}");
        builder.action(&transport_id, &action.label);
        action_ids.insert(transport_id, action.id.clone());
    }
    (builder.finalize(), action_ids)
}

fn response_action_id(
    transport_id: &str,
    action_ids: &HashMap<String, SharedString>,
) -> Option<Option<SharedString>> {
    if transport_id == DEFAULT_ACTION {
        Some(None)
    } else {
        action_ids.get(transport_id).cloned().map(Some)
    }
}

#[cfg(feature = "ashpd")]
mod portal {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};

    use ashpd::desktop::Icon;
    use ashpd::desktop::notification::{
        Button, Category, DisplayHint, Notification, NotificationProxy, Priority,
    };
    use futures::StreamExt as _;
    use futures::channel::mpsc;
    use gpui::{
        BackgroundExecutor, SharedString, SystemNotification, SystemNotificationResponse,
        SystemNotificationStyle,
    };

    use super::{DEFAULT_ACTION, response_action_id};

    /// Cap embedded cover art read for `Icon::Bytes` so D-Bus messages stay small.
    const MAX_PORTAL_ICON_BYTES: u64 = 2 * 1024 * 1024;

    pub(super) fn use_portal() -> bool {
        static SANDBOXED: OnceLock<bool> = OnceLock::new();
        *SANDBOXED.get_or_init(|| {
            std::env::var_os("FLATPAK_ID").is_some_and(|id| !id.is_empty())
                || Path::new("/.flatpak-info").exists()
        })
    }

    /// Cap tracked portal tags because `org.freedesktop.portal.Notification`
    /// emits no closed signal, so untagged notifications would otherwise
    /// accumulate across a long session.
    pub(super) const MAX_PORTAL_TAGS: usize = 64;

    struct PortalTag {
        generation: u64,
        seq: u64,
        action_ids: HashMap<String, SharedString>,
    }

    #[derive(Default)]
    struct PortalLiveInner {
        next_seq: u64,
        tags: HashMap<SharedString, PortalTag>,
    }

    #[derive(Default)]
    pub(super) struct PortalLiveTags(Mutex<PortalLiveInner>);

    impl PortalLiveTags {
        pub(super) fn post(
            &self,
            tag: &SharedString,
            action_ids: HashMap<String, SharedString>,
        ) -> (u64, bool) {
            let mut inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let (generation, had_previous) = match inner.tags.get(tag) {
                Some(entry) => (entry.generation.wrapping_add(1), true),
                None => (1, false),
            };
            if !had_previous && inner.tags.len() >= MAX_PORTAL_TAGS {
                if let Some(oldest) = inner
                    .tags
                    .iter()
                    .min_by_key(|(_, entry)| entry.seq)
                    .map(|(k, _)| k.clone())
                {
                    inner.tags.remove(&oldest);
                }
            }
            inner.next_seq = inner.next_seq.wrapping_add(1);
            let seq = inner.next_seq;
            inner.tags.insert(
                tag.clone(),
                PortalTag {
                    generation,
                    seq,
                    action_ids,
                },
            );
            (generation, had_previous)
        }

        pub(super) fn is_current(&self, tag: &SharedString, generation: u64) -> bool {
            let inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            inner.tags.get(tag).is_some_and(|e| e.generation == generation)
        }

        pub(super) fn remove_if_current(&self, tag: &SharedString, generation: u64) {
            let mut inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if inner.tags.get(tag).is_some_and(|e| e.generation == generation) {
                inner.tags.remove(tag);
            }
        }

        pub(super) fn dismiss(&self, tag: &str) -> bool {
            let mut inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            inner.tags.remove(tag).is_some()
        }

        pub(super) fn resolve_action(
            &self,
            id: &str,
            transport_id: &str,
        ) -> Option<(SharedString, Option<SharedString>)> {
            let inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let (tag, entry) = inner.tags.get_key_value(id)?;
            let action_id = response_action_id(transport_id, &entry.action_ids)?;
            Some((tag.clone(), action_id))
        }

        #[cfg(test)]
        pub(super) fn len(&self) -> usize {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).tags.len()
        }
    }

    pub(super) struct PortalState {
        live: Arc<PortalLiveTags>,
        proxy: Arc<smol::lock::Mutex<Option<NotificationProxy>>>,
        listener_active: Arc<AtomicBool>,
    }

    impl PortalState {
        pub(super) fn new() -> Self {
            Self {
                live: Arc::default(),
                proxy: Arc::new(smol::lock::Mutex::new(None)),
                listener_active: Arc::new(AtomicBool::new(false)),
            }
        }

        fn ensure_listener(
            &self,
            executor: &BackgroundExecutor,
            sender: mpsc::UnboundedSender<SystemNotificationResponse>,
        ) {
            if self.listener_active.swap(true, Ordering::AcqRel) {
                return;
            }
            let live = self.live.clone();
            let active = self.listener_active.clone();
            executor
                .spawn(async move {
                    run_action_listener(live, sender).await;
                    active.store(false, Ordering::Release);
                })
                .detach();
        }

        pub(super) fn show(
            &self,
            executor: &BackgroundExecutor,
            sender: mpsc::UnboundedSender<SystemNotificationResponse>,
            notification: SystemNotification,
            style: SystemNotificationStyle,
        ) {
            self.ensure_listener(executor, sender);
            let action_ids = build_action_map(&notification);
            let tag = notification.tag.clone();
            let (generation, had_previous) = self.live.post(&tag, action_ids);
            let live = self.live.clone();
            let proxy = self.proxy.clone();

            executor
                .spawn(async move {
                    let image_bytes = load_icon_bytes(style.image.clone()).await;
                    if !live.is_current(&tag, generation) {
                        return;
                    }
                    if let Err(error) = send_portal_notification(
                        &proxy,
                        &live,
                        generation,
                        &notification,
                        &style,
                        image_bytes,
                        had_previous,
                    )
                    .await
                    {
                        live.remove_if_current(&tag, generation);
                        log::warn!("failed to show portal notification: {error}");
                    }
                })
                .detach();
        }

        pub(super) fn dismiss(&self, executor: &BackgroundExecutor, tag: &str) {
            if !self.live.dismiss(tag) {
                return;
            }
            let tag = tag.to_owned();
            let proxy = self.proxy.clone();
            executor
                .spawn(async move {
                    if let Err(error) = remove_portal_notification(&proxy, &tag).await {
                        log::debug!("failed to dismiss portal notification: {error}");
                    }
                })
                .detach();
        }
    }

    async fn run_action_listener(
        live: Arc<PortalLiveTags>,
        sender: mpsc::UnboundedSender<SystemNotificationResponse>,
    ) {
        let proxy = match NotificationProxy::new().await {
            Ok(proxy) => proxy,
            Err(error) => {
                log::warn!("failed to connect to notification portal listener: {error}");
                return;
            }
        };
        let mut stream = match proxy.receive_action_invoked().await {
            Ok(stream) => stream,
            Err(error) => {
                log::warn!("failed to subscribe to notification portal actions: {error}");
                return;
            }
        };
        while let Some(action) = stream.next().await {
            if let Some((tag, action_id)) = live.resolve_action(action.id(), action.name()) {
                let _ = sender.unbounded_send(SystemNotificationResponse { tag, action_id });
            }
        }
    }

    async fn send_portal_notification(
        cached_proxy: &smol::lock::Mutex<Option<NotificationProxy>>,
        live: &PortalLiveTags,
        generation: u64,
        notification: &SystemNotification,
        style: &SystemNotificationStyle,
        image_bytes: Option<Vec<u8>>,
        had_previous: bool,
    ) -> ashpd::Result<()> {
        let mut guard = cached_proxy.lock().await;
        if !live.is_current(&notification.tag, generation) {
            return Ok(());
        }
        if guard.is_none() {
            *guard = Some(NotificationProxy::new().await?);
            if !live.is_current(&notification.tag, generation) {
                return Ok(());
            }
        }
        let Some(proxy) = guard.as_ref() else {
            return Ok(());
        };
        let version = proxy.version();
        if had_previous && version < 2 {
            let _ = proxy.remove_notification(&notification.tag).await;
            if !live.is_current(&notification.tag, generation) {
                return Ok(());
            }
        }
        let built =
            build_portal_notification(notification, style, image_bytes, had_previous, version);
        let result = proxy.add_notification(&notification.tag, built).await;
        if result.is_err() {
            *guard = None;
        }
        result
    }

    async fn remove_portal_notification(
        cached_proxy: &smol::lock::Mutex<Option<NotificationProxy>>,
        tag: &str,
    ) -> ashpd::Result<()> {
        let mut guard = cached_proxy.lock().await;
        if guard.is_none() {
            *guard = Some(NotificationProxy::new().await?);
        }
        let Some(proxy) = guard.as_ref() else {
            return Ok(());
        };
        let result = proxy.remove_notification(tag).await;
        if result.is_err() {
            *guard = None;
        }
        result
    }

    async fn load_icon_bytes(path: Option<PathBuf>) -> Option<Vec<u8>> {
        let path = path?;
        super::spawn_oneshot_io("gpui-notify-icon", move || {
            let metadata = std::fs::metadata(&path).ok()?;
            if metadata.len() == 0 || metadata.len() > MAX_PORTAL_ICON_BYTES {
                return None;
            }
            std::fs::read(&path).ok()
        })
        .await
        .flatten()
    }

    pub(super) fn build_action_map(
        notification: &SystemNotification,
    ) -> HashMap<String, SharedString> {
        notification
            .actions
            .iter()
            .enumerate()
            .map(|(index, action)| (format!("gpui-action-{index}"), action.id.clone()))
            .collect()
    }

    pub(super) fn build_portal_notification(
        notification: &SystemNotification,
        style: &SystemNotificationStyle,
        image_bytes: Option<Vec<u8>>,
        had_previous: bool,
        portal_version: u32,
    ) -> Notification {
        let mut built = Notification::new(&notification.title)
            .priority(if style.low_priority {
                Priority::Low
            } else {
                Priority::Normal
            })
            .default_action(DEFAULT_ACTION);

        if !notification.body.is_empty() {
            built = built.body(notification.body.as_str());
        }
        if let Some(bytes) = image_bytes {
            built = built.icon(Icon::Bytes(bytes));
        }
        for (index, action) in notification.actions.iter().enumerate() {
            let transport_id = format!("gpui-action-{index}");
            built = built.button(Button::new(&action.label, &transport_id));
        }
        if portal_version >= 2 {
            if let Some(category) = &style.category
                && let Ok(parsed) = category.parse::<Category>()
            {
                built = built.category(parsed);
            }
            let mut hints = Vec::new();
            if had_previous {
                hints.push(DisplayHint::ShowAsNew);
            }
            if style.timeout.is_some_and(|timeout| timeout.is_zero()) {
                hints.push(DisplayHint::Persistent);
            }
            if !hints.is_empty() {
                built = built.display_hint(hints);
            }
        }
        built
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caller_action_ids_do_not_collide_with_transport_action_ids() {
        let action_ids = HashMap::from([
            ("gpui-action-0".to_string(), SharedString::from("default")),
            ("gpui-action-1".to_string(), SharedString::from("__closed")),
        ]);

        assert_eq!(response_action_id(DEFAULT_ACTION, &action_ids), Some(None));
        assert_eq!(
            response_action_id("gpui-action-0", &action_ids),
            Some(Some("default".into()))
        );
        assert_eq!(
            response_action_id("gpui-action-1", &action_ids),
            Some(Some("__closed".into()))
        );
        assert_eq!(response_action_id("unknown", &action_ids), None);
    }

    fn sample_notification() -> SystemNotification {
        SystemNotification {
            tag: "irori-0".into(),
            title: "ZeroRanger installed".into(),
            body: "".into(),
            actions: Vec::new(),
        }
    }

    #[test]
    fn build_notification_adds_style_hints_and_timeout() {
        let style = SystemNotificationStyle {
            image: Some("/cache/thumbs/cover-160.jpg".into()),
            category: Some("transfer.complete".into()),
            low_priority: true,
            sound: false,
            timeout: Some(std::time::Duration::from_secs(15)),
        };
        let (built, _) =
            build_notification(Some("irori"), Some("Irori"), &sample_notification(), &style);

        assert_eq!(built.icon, "irori");
        for hint in [
            notify_rust::Hint::ImagePath("/cache/thumbs/cover-160.jpg".to_owned()),
            notify_rust::Hint::Category("transfer.complete".to_owned()),
            notify_rust::Hint::Urgency(notify_rust::Urgency::Low),
        ] {
            assert!(built.hints.contains(&hint), "missing {hint:?}");
        }
        assert_eq!(built.timeout, notify_rust::Timeout::Milliseconds(15_000));

        let (plain, _) = build_notification(
            Some("irori"),
            Some("Irori"),
            &sample_notification(),
            &SystemNotificationStyle::default(),
        );
        assert_eq!(
            plain.timeout,
            notify_rust::Timeout::Default,
            "the desktop's own setting"
        );

        let until_closed = SystemNotificationStyle {
            timeout: Some(std::time::Duration::ZERO),
            ..SystemNotificationStyle::default()
        };
        let (kept, _) = build_notification(
            Some("irori"),
            Some("Irori"),
            &sample_notification(),
            &until_closed,
        );
        assert_eq!(kept.timeout, notify_rust::Timeout::Never);
    }

    #[test]
    fn escape_markup_keeps_plain_text_as_written() {
        assert_eq!(
            escape_markup("Ratchet & Clank, <Untitled> > 2"),
            "Ratchet &amp; Clank, &lt;Untitled&gt; &gt; 2"
        );
        assert!(matches!(
            escape_markup("Ready to play · ✅"),
            Cow::Borrowed("Ready to play · ✅")
        ));
    }

    #[test]
    fn reposted_tag_closes_the_older_notification() {
        let live = LiveTags::<u32>::default();
        let tag = SharedString::from("irori-dl");

        let (first, older) = live.post(&tag);
        assert_eq!(older, None);
        assert!(live.shown(&tag, first, Arc::new(7)));

        let (second, older) = live.post(&tag);
        assert_eq!(
            older.as_deref(),
            Some(&7),
            "closed before the new one shows"
        );
        assert!(live.shown(&tag, second, Arc::new(8)));
        assert!(!live.is_current(&tag, first));
        assert!(live.is_current(&tag, second));

        // The older listener closing leaves the newer one's entry alone.
        live.closed(&tag, first);
        assert!(live.is_current(&tag, second));
        live.closed(&tag, second);
        let (third, older) = live.post(&tag);
        assert_eq!((third, older), (1, None));
    }

    #[test]
    fn superseded_or_dismissed_post_rejects_late_shown_handle() {
        let live = LiveTags::<u32>::default();
        let tag = SharedString::from("irori-race");

        let (first, _) = live.post(&tag);
        let (second, _) = live.post(&tag);
        assert!(
            !live.shown(&tag, first, Arc::new(1)),
            "stale show must close itself"
        );
        assert!(live.shown(&tag, second, Arc::new(2)));
        assert_eq!(live.dismiss(&tag).as_deref(), Some(&2));
        assert!(!live.is_current(&tag, second));
        assert_eq!(live.dismiss(&tag), None);
    }

    #[test]
    fn build_notification_sets_icon_and_desktop_entry_from_app_identifier() {
        let (built, _) = build_notification(
            Some("irori"),
            Some("Irori"),
            &sample_notification(),
            &SystemNotificationStyle::default(),
        );

        assert_eq!(built.appname, "Irori");
        assert_eq!(built.icon, "irori");
        assert!(
            built
                .hints
                .contains(&notify_rust::Hint::DesktopEntry("irori".to_owned()))
        );
    }

    #[test]
    fn build_notification_strips_desktop_suffix_from_app_identifier() {
        let (built, _) = build_notification(
            Some("app.irori.Irori.desktop"),
            Some("Irori"),
            &sample_notification(),
            &SystemNotificationStyle::default(),
        );

        assert_eq!(built.icon, "app.irori.Irori");
        assert!(built.hints.contains(&notify_rust::Hint::DesktopEntry(
            "app.irori.Irori".to_owned()
        )));
    }

    #[test]
    fn build_notification_omits_icon_and_desktop_entry_when_identifier_is_empty() {
        for identifier in [None, Some(""), Some("   "), Some(".desktop")] {
            let (built, _) = build_notification(
                identifier,
                Some("Irori"),
                &sample_notification(),
                &SystemNotificationStyle::default(),
            );

            assert!(built.icon.is_empty());
            assert!(
                !built
                    .hints
                    .iter()
                    .any(|hint| matches!(hint, notify_rust::Hint::DesktopEntry(_)))
            );
        }
    }

    #[cfg(feature = "ashpd")]
    #[test]
    fn portal_notification_gates_v2_fields_by_portal_version() {
        let notification = SystemNotification {
            tag: "irori-dl".into(),
            title: "ZeroRanger installed".into(),
            body: "Ready to play".into(),
            actions: vec![gpui::SystemNotificationAction {
                id: "play".into(),
                label: "Play".into(),
            }],
        };
        let style = SystemNotificationStyle {
            image: None,
            category: Some("transfer.complete".into()),
            low_priority: true,
            sound: false,
            timeout: Some(std::time::Duration::ZERO),
        };

        let v1 = portal::build_portal_notification(
            &notification,
            &style,
            Some(vec![1, 2, 3]),
            true,
            1,
        );
        let v1_debug = format!("{v1:?}");
        assert!(v1_debug.contains("ZeroRanger installed"), "{v1_debug}");
        assert!(v1_debug.contains("Ready to play"), "{v1_debug}");
        assert!(v1_debug.contains("gpui-action-0"), "{v1_debug}");
        assert!(v1_debug.contains("Bytes([1, 2, 3])"), "{v1_debug}");
        assert!(v1_debug.contains("category: None"), "{v1_debug}");
        assert!(v1_debug.contains("display_hint: []"), "{v1_debug}");

        let v2 = portal::build_portal_notification(&notification, &style, None, true, 2);
        let v2_debug = format!("{v2:?}");
        assert!(v2_debug.contains("transfer.complete"), "{v2_debug}");
        assert!(v2_debug.contains("ShowAsNew"), "{v2_debug}");
        assert!(v2_debug.contains("Persistent"), "{v2_debug}");
    }

    #[cfg(feature = "ashpd")]
    #[test]
    fn portal_live_tags_track_actions_replacement_and_dismissal() {
        let live = portal::PortalLiveTags::default();
        let tag = SharedString::from("irori-dl");

        let (gen1, had_prev1) = live.post(
            &tag,
            HashMap::from([("gpui-action-0".into(), SharedString::from("play"))]),
        );
        assert_eq!((gen1, had_prev1), (1, false));
        assert!(live.is_current(&tag, gen1));
        assert_eq!(
            live.resolve_action("irori-dl", DEFAULT_ACTION),
            Some((tag.clone(), None))
        );
        assert_eq!(
            live.resolve_action("irori-dl", "gpui-action-0"),
            Some((tag.clone(), Some(SharedString::from("play"))))
        );
        assert_eq!(live.resolve_action("irori-dl", "unknown"), None);

        let (gen2, had_prev2) = live.post(
            &tag,
            HashMap::from([("gpui-action-0".into(), SharedString::from("retry"))]),
        );
        assert_eq!((gen2, had_prev2), (2, true));
        assert!(!live.is_current(&tag, gen1));
        live.remove_if_current(&tag, gen1);
        assert!(live.is_current(&tag, gen2));
        assert_eq!(
            live.resolve_action("irori-dl", "gpui-action-0"),
            Some((tag.clone(), Some(SharedString::from("retry"))))
        );

        assert!(live.dismiss("irori-dl"));
        assert!(!live.dismiss("irori-dl"));
        assert_eq!(live.resolve_action("irori-dl", DEFAULT_ACTION), None);
    }

    #[cfg(feature = "ashpd")]
    #[test]
    fn portal_live_tags_evicts_oldest_entries_at_capacity() {
        let live = portal::PortalLiveTags::default();
        for i in 0..(portal::MAX_PORTAL_TAGS + 5) {
            let tag = SharedString::from(format!("irori-{i}"));
            live.post(&tag, HashMap::new());
        }
        assert_eq!(live.len(), portal::MAX_PORTAL_TAGS);
        assert_eq!(live.resolve_action("irori-0", DEFAULT_ACTION), None);
        assert_eq!(live.resolve_action("irori-4", DEFAULT_ACTION), None);
        assert!(live.resolve_action("irori-5", DEFAULT_ACTION).is_some());
        let newest = format!("irori-{}", portal::MAX_PORTAL_TAGS + 4);
        assert!(live.resolve_action(&newest, DEFAULT_ACTION).is_some());
    }

    /// Talks to the live desktop portal (`org.freedesktop.portal.Notification`).
    /// Run with:
    /// `cargo test -p gpui-pre-linux system_notifications::tests::portal_notification_add_and_remove -- --ignored --nocapture`
    #[cfg(feature = "ashpd")]
    #[test]
    #[ignore = "needs a desktop session with a notification portal"]
    fn portal_notification_add_and_remove() {
        smol::block_on(async {
            let proxy = ashpd::desktop::notification::NotificationProxy::new()
                .await
                .expect("connect to org.freedesktop.portal.Notification");
            let version = proxy.version();
            let notification = SystemNotification {
                tag: "irori-portal-live-test".into(),
                title: "Irori portal test".into(),
                body: "Sent via org.freedesktop.portal.Notification".into(),
                actions: vec![gpui::SystemNotificationAction {
                    id: "open".into(),
                    label: "Open".into(),
                }],
            };
            let style = SystemNotificationStyle {
                category: Some("transfer.complete".into()),
                ..SystemNotificationStyle::default()
            };
            // Minimal valid 1x1 PNG bytes to exercise Icon::Bytes over D-Bus.
            let png_bytes = vec![
                0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
                0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
                0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
                0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
                0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
            ];
            let built = portal::build_portal_notification(
                &notification,
                &style,
                Some(png_bytes),
                false,
                version,
            );
            proxy
                .add_notification(&notification.tag, built)
                .await
                .expect("AddNotification via portal");
            proxy
                .remove_notification(&notification.tag)
                .await
                .expect("RemoveNotification via portal");
        });
    }
}
