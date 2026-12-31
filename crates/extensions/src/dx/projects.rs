//! Desktop project creation and preparation of reviewed starter sources.
use super::{ExtensionKind, handle_ext_new};
use anyhow::{Context as _, Result, ensure};
use std::path::Path;

pub fn create_project(path: &Path, kind: ExtensionKind) -> Result<()> {
    std::fs::create_dir(path).context("choose a new project folder")?;
    let result = handle_ext_new(path, kind)?;
    ensure!(result.exit_code == 0, "{}", result.stderr);
    Ok(())
}

#[cfg(test)]
pub(crate) fn package_example(
    tmp: &Path,
    manifest: &str,
    script: &str,
) -> Result<std::path::PathBuf> {
    let dir = example_sources(tmp, manifest, script)?;
    let zip = tmp.join("preview.irori-ext.zip");
    let built = super::handle_ext_build_to(&dir, Some(&zip))?;
    ensure!(built.exit_code == 0, "{}", built.stderr);
    Ok(zip)
}

#[cfg(test)]
fn example_sources(tmp: &Path, manifest: &str, script: &str) -> Result<std::path::PathBuf> {
    let dir = tmp.join("source");
    std::fs::create_dir(&dir)?;
    std::fs::write(dir.join("extension.json"), manifest)?;
    std::fs::write(dir.join("index.js"), script)?;
    Ok(dir)
}
