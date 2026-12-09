//! Safe archive extraction, executable detection, and release file indexing.

use std::fs::File;
use std::io::{self, BufReader, Read as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::InstallPlatform;
use irori_core::archive_guard;
use irori_core::process::CancellationToken;
use irori_recomp_api::AssetKind;

const NOT_GAME_EXE: &[&str] = &[
    "unins",
    "uninstall",
    "crashhandler",
    "crashreport",
    "crashpad",
    "vc_redist",
    "vcredist",
    "dxsetup",
    "dotnet",
    "redist",
    "server",
    "dedicated",
    "shader-translator",
    "updater",
];

/// Windows installer type detected from file headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsSetup {
    Inno,
    Nsis,
    Msi,
}

const SNIFF_BYTES: u64 = 8 << 20;

/// Sniff whether `path` is a known silent Windows installer (Inno, NSIS, MSI).
pub fn detect_windows_setup(path: &Path, name: &str) -> Option<WindowsSetup> {
    let low = name.to_ascii_lowercase();
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(SNIFF_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    if low.ends_with(".msi") && head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Some(WindowsSetup::Msi);
    }
    if !low.ends_with(".exe") || !head.starts_with(b"MZ") {
        return None;
    }
    let has = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
    if has(b"Inno Setup") {
        Some(WindowsSetup::Inno)
    } else if has(b"NullsoftInst") || has(b"Nullsoft.NSIS") {
        Some(WindowsSetup::Nsis)
    } else {
        None
    }
}

/// Command arguments to run `setup` silently into `dir`.
pub fn windows_setup_args(
    setup: WindowsSetup,
    file: &Path,
    dir: &Path,
    log: &Path,
    native: bool,
) -> Vec<String> {
    let win_path = |p: &Path| {
        let s = p.to_string_lossy().replace('/', "\\");
        if native { s } else { format!("Z:{s}") }
    };
    match setup {
        WindowsSetup::Inno => vec![
            file.to_string_lossy().into_owned(),
            "/VERYSILENT".into(),
            "/SUPPRESSMSGBOXES".into(),
            "/NORESTART".into(),
            "/NOICONS".into(),
            "/SP-".into(),
            format!("/DIR={}", win_path(dir)),
            format!("/LOG={}", win_path(log)),
        ],
        WindowsSetup::Nsis => vec![
            file.to_string_lossy().into_owned(),
            "/S".into(),
            format!("/D={}", win_path(dir)),
        ],
        WindowsSetup::Msi => vec![
            "msiexec".into(),
            "/i".into(),
            win_path(file),
            "/qn".into(),
            "/norestart".into(),
            format!("TARGETDIR={}", win_path(dir)),
            format!("INSTALLDIR={}", win_path(dir)),
            format!("/l*v={}", win_path(log)),
        ],
    }
}

/// Unpack a synchronous archive (`.zip`, `.tar.*`, `.AppImage`, `.exe` plain) into `dest`.
pub fn unpack_sync(
    archive: &Path,
    name: &str,
    kind: AssetKind,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let open = || {
        File::open(archive)
            .map(BufReader::new)
            .with_context(|| format!("opening {}", archive.display()))
    };
    match kind {
        AssetKind::Zip => unzip(archive, dest, cancel)?,
        AssetKind::Tar => untar(open()?, dest, cancel)?,
        AssetKind::TarGz => untar(flate2::read::GzDecoder::new(open()?), dest, cancel)?,
        AssetKind::TarXz => untar(xz2::read::XzDecoder::new(open()?), dest, cancel)?,
        AssetKind::TarZst => untar(zstd::stream::read::Decoder::new(open()?)?, dest, cancel)?,
        AssetKind::TarBz2 => untar(bzip2::read::BzDecoder::new(open()?), dest, cancel)?,
        AssetKind::AppImage | AssetKind::PortableExe => {
            let file_name = Path::new(name)
                .file_name()
                .filter(|f| !f.is_empty())
                .context("release asset has no file name")?;
            let target = dest.join(file_name);
            std::fs::copy(archive, &target)
                .with_context(|| format!("copying {}", target.display()))?;
            if kind == AssetKind::AppImage {
                ensure_executable(&target);
            }
            return Ok(());
        }
        _ => bail!("{name} is handled asynchronously or unsupported"),
    }
    unwrap_single_top_dir(dest)?;
    Ok(())
}

/// Unpack a macOS `.dmg` read-only using `hdiutil` and `ditto`.
#[cfg(target_os = "macos")]
pub async fn unpack_dmg(dmg: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    use irori_core::process::{CommandSpec, RunOptions, run};
    tokio::fs::create_dir_all(dest).await?;
    let mount = dest.with_file_name(format!(
        ".{}.dmg-mount",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = tokio::fs::create_dir_all(&mount).await;
    let attach = CommandSpec::new("hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(mount.as_os_str())
        .arg(dmg.as_os_str());
    run(&attach, RunOptions::default().cancel(cancel.clone()))
        .await?
        .check()
        .context("could not mount macOS disk image")?;
    let mut copied = Ok(());
    if let Ok(mut entries) = tokio::fs::read_dir(&mount).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            if entry.file_type().await.is_ok_and(|t| t.is_symlink()) {
                continue;
            }
            let ditto = CommandSpec::new("ditto")
                .arg(entry.path())
                .arg(dest.join(&name));
            if let Err(e) = run(&ditto, RunOptions::default().cancel(cancel.clone()))
                .await
                .and_then(|r| r.check())
            {
                copied = Err(e);
                break;
            }
        }
    }
    let detach = CommandSpec::new("hdiutil")
        .args(["detach", "-force"])
        .arg(mount.as_os_str());
    let _ = run(&detach, RunOptions::default()).await;
    let _ = tokio::fs::remove_dir(&mount).await;
    copied
}

#[cfg(not(target_os = "macos"))]
pub async fn unpack_dmg(_dmg: &Path, _dest: &Path, _cancel: &CancellationToken) -> Result<()> {
    bail!("macOS disk images (.dmg) can only be unpacked on macOS")
}

fn unzip(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file).context("invalid zip archive")?;
    for i in 0..zip.len() {
        if cancel.is_cancelled() {
            bail!("cancelled");
        }
        let mut entry = zip.by_index(i)?;
        let Some(rel) = entry
            .enclosed_name()
            .as_deref()
            .and_then(archive_guard::relative_entry_path)
        else {
            continue;
        };
        archive_guard::ensure_no_symlinks(dest, &rel)?;
        let out = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut dst = File::create(&out)?;
        io::copy(&mut entry, &mut dst)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode()
            && (mode & 0o111 != 0)
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
        }
    }
    Ok(())
}

fn untar<R: io::Read>(reader: R, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let mut tar = tar::Archive::new(reader);
    for entry in tar.entries()? {
        if cancel.is_cancelled() {
            bail!("cancelled");
        }
        let mut entry = entry?;
        let raw_path = entry.path()?.into_owned();
        let Some(rel) = archive_guard::relative_entry_path(&raw_path) else {
            continue;
        };
        archive_guard::ensure_no_symlinks(dest, &rel)?;
        let out = dest.join(&rel);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else if kind.is_file() {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut dst = File::create(&out)?;
            io::copy(&mut entry, &mut dst)?;
            #[cfg(unix)]
            if let Ok(mode) = entry.header().mode()
                && (mode & 0o111 != 0)
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ =
                    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
            }
        } else if kind.is_symlink()
            && let Ok(Some(link)) = entry.link_name()
        {
            create_tar_symlink(dest, &rel, &link, &out)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn create_tar_symlink(dest: &Path, rel: &Path, link: &Path, out: &Path) -> Result<()> {
    if archive_guard::check_symlink(dest, rel, link)? {
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::os::unix::fs::symlink(link, out);
    }
    Ok(())
}

#[cfg(not(unix))]
fn create_tar_symlink(dest: &Path, rel: &Path, link: &Path, _out: &Path) -> Result<()> {
    let _ = archive_guard::check_symlink(dest, rel, link)?;
    Ok(())
}

/// If an archive unwrapped into a single top-level directory (not a `.app`
/// bundle), lift its children directly into `dest`.
pub fn unwrap_single_top_dir(dest: &Path) -> Result<()> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dest)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy() != "__MACOSX")
        })
        .collect();
    if entries.len() != 1 {
        return Ok(());
    }
    let only = &entries[0];
    if !only.is_dir()
        || only
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        return Ok(());
    }
    // Rename aside in case a child shares the wrapper folder's name.
    let tmp = dest.join(".irori-unwrap-tmp");
    std::fs::rename(only, &tmp)?;
    for child in std::fs::read_dir(&tmp)?.flatten() {
        let target = dest.join(child.file_name());
        std::fs::rename(child.path(), target)?;
    }
    let _ = std::fs::remove_dir(&tmp);
    Ok(())
}

/// Detect the main executable relative to `root`, preferring `preferred_names`.
pub fn detect_executable(
    root: &Path,
    platform: InstallPlatform,
    preferred_names: &[String],
) -> Option<PathBuf> {
    for raw in preferred_names {
        if let Ok(rel) = irori_recomp_api::safe_rel_path(raw)
            && !rel.as_os_str().is_empty()
            && root.join(&rel).exists()
        {
            return Some(rel);
        }
        // Also match by file stem when Windows `.exe` name is given on Linux.
        let stem = Path::new(raw)
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase());
        if let Some(stem) = stem {
            let candidates = list_executables(root, platform);
            if let Some(hit) = candidates.into_iter().find(|p| {
                p.file_stem()
                    .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase() == stem)
            }) {
                return Some(hit);
            }
        }
    }
    list_executables(root, platform).into_iter().next()
}

/// List candidate executables relative to `root`, sorted shallowest then largest.
pub fn list_executables(root: &Path, platform: InstallPlatform) -> Vec<PathBuf> {
    let mut found: Vec<(usize, u64, PathBuf)> = Vec::new();
    walk_executables(root, root, 0, platform, &mut found);
    irori_core::util::sort_by(&mut found, |a, b| {
        a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2))
    });
    found.into_iter().map(|(_, _, p)| p).collect()
}

fn walk_executables(
    root: &Path,
    dir: &Path,
    depth: usize,
    platform: InstallPlatform,
    out: &mut Vec<(usize, u64, PathBuf)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if NOT_GAME_EXE.iter().any(|n| name.contains(n)) || name == "__macosx" {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        if meta.is_dir() {
            if name.ends_with(".app") {
                if platform == InstallPlatform::Mac {
                    out.push((depth, 0, rel));
                }
                continue;
            }
            if depth < 4 {
                walk_executables(root, &path, depth + 1, platform, out);
            }
            continue;
        }
        let is_cand = match platform {
            InstallPlatform::Windows => name.ends_with(".exe"),
            InstallPlatform::Linux => is_linux_binary(&path, &name),
            InstallPlatform::Mac => is_macho(&path),
            InstallPlatform::Browser => false,
        };
        if is_cand {
            out.push((depth, meta.len(), rel));
        }
    }
}

fn is_linux_binary(path: &Path, low: &str) -> bool {
    if low.ends_with(".appimage") {
        return true;
    }
    if low.contains(".so.") || low.ends_with(".so") || low.ends_with(".dll") {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() {
        return false;
    }
    magic == *b"\x7fELF" || (low.ends_with(".sh") && magic.starts_with(b"#!"))
}

fn is_macho(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() {
        return false;
    }
    matches!(
        magic,
        [0xCF, 0xFA, 0xED, 0xFE]
            | [0xFE, 0xED, 0xFA, 0xCF]
            | [0xCA, 0xFE, 0xBA, 0xBE]
            | [0xBE, 0xBA, 0xFE, 0xCA]
    )
}

/// Collect all non-symlink file paths relative to `root` (stored in the release manifest).
pub fn collect_relative_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect_walk(root, root, &mut out);
    out.sort();
    out
}

fn collect_walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_walk(root, &path, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Compute total bytes under `dir` without following symlinks.
pub fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match std::fs::symlink_metadata(e.path()) {
            Ok(m) if m.file_type().is_symlink() => 0,
            Ok(m) if m.is_dir() => folder_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(unix)]
pub fn ensure_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    if let Ok(meta) = std::fs::metadata(path)
        && meta.is_file()
    {
        let mode = meta.permissions().mode();
        if mode & 0o111 == 0 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o755));
        }
    }
}

#[cfg(not(unix))]
pub fn ensure_executable(_path: &Path) {}
