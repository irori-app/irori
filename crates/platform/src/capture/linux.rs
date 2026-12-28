//! Linux: KDE KWin active-monitor capture when running on Plasma, else the
//! desktop portal, else grim (see the parent module).

use std::collections::HashMap;
use std::io::Read as _;
use std::os::fd::AsFd as _;
use std::time::Duration;

use super::*;
use anyhow::{Context as _, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, RunOptions};

/// Upper bound for a single raw uncompressed screenshot buffer (128 MiB,
/// comfortably holding an 8K 32-bit frame).
const MAX_RAW_SCREENSHOT_BYTES: u64 = 128 * 1024 * 1024;
const KWIN_CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);

fn metadata_u32(map: &HashMap<String, zbus::zvariant::OwnedValue>, key: &str) -> Result<u32> {
    let val = map
        .get(key)
        .with_context(|| format!("KWin ScreenShot2 reply missing `{key}`"))?;
    u32::try_from(val)
        .or_else(|_| {
            i32::try_from(val)
                .and_then(|v| u32::try_from(v).map_err(|_| zbus::zvariant::Error::IncorrectType))
        })
        .map_err(|_| anyhow::anyhow!("KWin ScreenShot2 `{key}` was not an integer"))
}

async fn kwin_active_screen(target: &Path) -> Result<PathBuf> {
    use zbus::zvariant::{Fd, OwnedValue, Value};

    let (reader, writer) = std::io::pipe().context("creating screenshot pipe")?;
    let read_task = irori_core::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        reader
            .take(MAX_RAW_SCREENSHOT_BYTES + 1)
            .read_to_end(&mut buf)
            .context("reading KWin screenshot stream")?;
        if (buf.len() as u64) > MAX_RAW_SCREENSHOT_BYTES {
            bail!("KWin screenshot exceeded {MAX_RAW_SCREENSHOT_BYTES} bytes");
        }
        Ok(buf)
    });

    let call = async {
        let conn = zbus::Connection::session().await?;
        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("include-decoration", Value::Bool(false));
        options.insert("include-cursor", Value::Bool(false));
        options.insert("native-resolution", Value::Bool(true));

        let reply = conn
            .call_method(
                Some("org.kde.KWin.ScreenShot2"),
                "/org/kde/KWin/ScreenShot2",
                Some("org.kde.KWin.ScreenShot2"),
                "CaptureActiveScreen",
                &(options, Fd::Borrowed(writer.as_fd())),
            )
            .await?;
        drop(writer);
        let meta: HashMap<String, OwnedValue> = reply.body().deserialize()?;
        Ok::<_, anyhow::Error>(meta)
    };

    let meta = tokio::time::timeout(KWIN_CAPTURE_TIMEOUT, call)
        .await
        .context("KWin ScreenShot2 timed out")??;
    let raw = tokio::time::timeout(KWIN_CAPTURE_TIMEOUT, read_task)
        .await
        .context("reading KWin screenshot timed out")?
        .context("screenshot reader task failed")??;

    let width = metadata_u32(&meta, "width")?;
    let height = metadata_u32(&meta, "height")?;
    let stride = metadata_u32(&meta, "stride")?;
    let format = metadata_u32(&meta, "format")?;

    let target = target.to_path_buf();
    irori_core::task::spawn_blocking(move || -> Result<PathBuf> {
        let rgba = kwin_qimage_to_rgba(&raw, width, height, stride, format)?;
        let img = image::RgbaImage::from_raw(width, height, rgba)
            .context("invalid KWin screenshot dimensions")?;
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png)
            .context("encoding KWin screenshot as PNG")?;
        irori_core_io::json_store::write_bytes(&target, &png.into_inner())?;
        Ok(target)
    })
    .await
    .context("encoding KWin screenshot task failed")?
}

async fn portal() -> Result<PathBuf> {
    use ashpd::desktop::screenshot::Screenshot;
    let response = Screenshot::request()
        .interactive(false)
        .modal(false)
        .send()
        .await?
        .response()?;
    file_uri_path(response.uri().as_str()).context("The desktop saved the screenshot elsewhere")
}

pub(super) async fn capture(target: &Path) -> Result<PathBuf> {
    if is_kde_desktop(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref()) {
        match kwin_active_screen(target).await {
            Ok(path) => return Ok(path),
            Err(e) => {
                tracing::debug!("KWin ScreenShot2 unavailable, falling back to portal: {e:#}");
            }
        }
    }
    let portal_error = match portal().await {
        Ok(path) => {
            let target = target.to_path_buf();
            return irori_core::task::spawn_blocking(move || settle(&path, &target))
                .await
                .context("Could not save the screenshot");
        }
        Err(e) => e,
    };
    let Some(grim) = irori_core_io::host::find_program("grim").await else {
        bail!("The desktop took no screenshot: {portal_error:#}");
    };
    if let Some(dir) = target.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let spec = irori_core_io::host::command(CommandSpec::new(grim).arg(target));
    process::run(&spec, RunOptions::default()).await?.check()?;
    Ok(target.to_path_buf())
}
