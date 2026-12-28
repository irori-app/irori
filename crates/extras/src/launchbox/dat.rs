//! MAME 2003-Plus's machine list ([`super::MAME_DAT_URL`]), fetched with the
//! index: names for the sets [`super::mame`] lacks.

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;
use tokio::io::AsyncWriteExt as _;

use super::{DAT_FILE, Index, IndexState, mame};

/// The machine list while it downloads; about 25 MB.
pub(super) const DAT_PART: &str = "mame-dat.xml.part";
/// The machine list is no bigger than this.
const MAX_DAT_DOWNLOAD: u64 = 256 << 20;

impl Index {
    /// Download the machine list when it changed (its ETag in `state`) and
    /// save the names it gives. Only names arcade sets, so a failure is
    /// logged and the names read before are kept.
    pub(super) async fn refresh_dat(&self, state: &mut IndexState) {
        if self.dat_url.is_empty() {
            return;
        }
        match self.download_dat(state.dat_etag.as_deref()).await {
            Ok(Some(etag)) => state.dat_etag = etag,
            Ok(None) => {}
            Err(e) => tracing::warn!("updating the MAME machine list: {e:#}"),
        }
    }

    /// `Ok(None)` when the list is unchanged, else the new list's ETag.
    async fn download_dat(&self, etag: Option<&str>) -> Result<Option<Option<String>>> {
        let names = self.dir.join(DAT_FILE);
        let mut request = irori_core_io::http::download_client().get(&self.dat_url);
        if let Some(etag) = etag
            && tokio::fs::try_exists(&names).await.unwrap_or(false)
        {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        let response = request
            .send()
            .await
            .map_err(|e| e.without_url())
            .context("Could not reach the MAME machine list")?;
        if response.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        let mut response = response
            .error_for_status()
            .map_err(|e| e.without_url())
            .context("The MAME machine list could not be downloaded")?;
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if response
            .content_length()
            .is_some_and(|n| n > MAX_DAT_DOWNLOAD)
        {
            bail!("The MAME machine list is larger than Irori expects");
        }
        tokio::fs::create_dir_all(&self.dir).await?;
        let part = self.dir.join(DAT_PART);
        let downloaded = async {
            let mut file = tokio::fs::File::create(&part).await?;
            let mut written = 0u64;
            while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
                written += chunk.len() as u64;
                if written > MAX_DAT_DOWNLOAD {
                    bail!("The MAME machine list is larger than Irori expects");
                }
                file.write_all(&chunk).await?;
            }
            file.flush().await?;
            drop(file);
            let read = part.clone();
            irori_core::task::spawn_blocking(move || -> Result<()> {
                let list = mame::read_dat(std::fs::File::open(&read)?)?;
                json_store::write(&names, &list).context("Could not save the MAME names")
            })
            .await
            .context("reading the MAME machine list stopped")?
        }
        .await;
        let _ = tokio::fs::remove_file(&part).await;
        downloaded.map(|()| Some(etag))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use irori_depot::test_server::{Resp, TestServer};

    use super::super::tests::archive;
    use super::super::{Index, parse};
    use super::*;

    #[tokio::test]
    async fn the_machine_list_names_the_sets_launchbox_lacks() {
        let body = archive(parse::tests::FIXTURE);
        let dat_broken = Arc::new(AtomicBool::new(false));
        let broken = dat_broken.clone();
        let server = TestServer::start(move |req| {
            if req.path == "/Metadata.zip" {
                return Resp {
                    status: 200,
                    body: body.clone(),
                    ..Default::default()
                };
            }
            if broken.load(Ordering::SeqCst) {
                return Resp {
                    status: 200,
                    body: b"<mame><game name=\"x\"></mame>".to_vec(),
                    ..Default::default()
                };
            }
            if req.header("If-None-Match") == Some("\"d1\"") {
                return Resp::status(304);
            }
            Resp {
                status: 200,
                headers: vec![("ETag".into(), "\"d1\"".into())],
                body: mame::tests::DAT_FIXTURE.as_bytes().to_vec(),
                ..Default::default()
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let index = Index::with_urls(
            dir.path().to_path_buf(),
            server.url("/Metadata.zip"),
            server.url("/mame2003-plus.xml"),
        );
        let platforms = parse::tests::platforms();

        index.refresh(&platforms, true).await.unwrap();
        let names = index.mame_names().unwrap();
        // LaunchBox's name wins; the list names what LaunchBox lacks.
        assert_eq!(names["3countb"].name, "3 Count Bout");
        assert!(names["3countb"].version.is_empty());
        assert_eq!(names["3wonderu"].name, "Three Wonders");
        assert_eq!(names["3wonderu"].version, ["US 910520"]);
        assert_eq!(index.state().dat_etag.as_deref(), Some("\"d1\""));
        assert!(!dir.path().join(DAT_PART).exists());

        // Unchanged, the list is asked with its ETag and kept.
        index.refresh(&platforms, true).await.unwrap();
        let asked = server.requests();
        let last = asked.last().unwrap();
        assert_eq!(last.header("If-None-Match"), Some("\"d1\""));
        assert_eq!(
            index.mame_names().unwrap()["3wonderu"].name,
            "Three Wonders"
        );

        // A broken list only logs: the index still builds, with the old names.
        dat_broken.store(true, Ordering::SeqCst);
        index.refresh(&platforms, true).await.unwrap();
        assert!(index.state().has_index());
        let names = index.mame_names().unwrap();
        assert_eq!(names["3countb"].name, "3 Count Bout");
        assert_eq!(names["3wonderu"].name, "Three Wonders");
        assert!(!dir.path().join(DAT_PART).exists());

        index.remove().await.unwrap();
        assert_eq!(index.size(), 0);
    }
}
