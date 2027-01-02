use super::*;
/// Persist an imported widget asset under its generated local key.
/// Identical imports are idempotent. Existing files are never replaced.
pub fn save_widget_art(key: &str, still: &[u8], bytes: &[u8]) -> Result<()> {
    use std::io::Write as _;
    anyhow::ensure!(
        key.len() == 16 && key.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid widget key"
    );
    let root = irori_core::Paths::get().data.join("widget-art");
    std::fs::create_dir_all(&root)?;
    for (ext, bytes) in [("png", still), ("art", bytes)] {
        let path = root.join(format!("{key}.{ext}"));

        match std::fs::File::create_new(&path) {
            Ok(mut file) => file.write_all(bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => anyhow::ensure!(
                read_bounded_no_symlink(&path, bytes.len())? == bytes,
                "media collision"
            ),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
