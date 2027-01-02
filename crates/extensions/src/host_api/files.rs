//! Capability-handle filesystem (`host.files.*`) and bundle assets (`host.assets.*`).
//! Reads open descriptors via [`ConfinedDir`] (`O_NOFOLLOW`/`openat`) to prevent symlink TOCTOU.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use base64::Engine as _;
use irori_addon_options::{FileAccess, FileGrantTarget, FilePickKind, FilePickPermission};
use irori_core::paths::sanitize;
use irori_core_io::json_store;
use irori_platform::confined_fs::ConfinedDir;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ExtensionStorageLayout;
use super::fs::{ConfinedFsCapability, ConfinedFsPolicy};

pub const MAX_HANDLE_READ_BYTES: usize = 2 * 1024 * 1024;
const MAX_SAVE_AS_BYTES: usize = 8 * 1024 * 1024;
const MAX_GRANTS: usize = 64;
const MAX_PROGS: usize = 200;
const IGNORED_PROGS: &str = "unins uninstall setup vcredist dxsetup dotnet redist crashhandler crashreporter unitycrashhandler ue4prereq ueprereq easyanticheat_setup battleye installscript vc_redist";

pub type FilePickerHook = Arc<dyn Fn(&str, &FilePickPermission) -> Option<PathBuf> + Send + Sync>;
pub type SaveAsHook = Arc<dyn Fn(&str, &str) -> Option<PathBuf> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHandleGrant {
    pub id: String,
    pub ext_id: String,
    pub path: PathBuf,
    pub kind: FilePickKind,
    pub access: FileAccess,
    pub purpose: String,
    #[serde(default)]
    pub is_parent_grant: bool,
    pub created_at_unix: u64,
}

pub struct FileHandleStore {
    layout: Arc<ExtensionStorageLayout>,
    fs: Arc<ConfinedFsCapability>,
    policy: ConfinedFsPolicy,
    cache: RwLock<BTreeMap<String, Vec<FileHandleGrant>>>,
    bundle_dirs: RwLock<BTreeMap<String, PathBuf>>,
    move_locks: Mutex<BTreeSet<PathBuf>>,
    picker_hook: RwLock<Option<FilePickerHook>>,
    save_as_hook: RwLock<Option<SaveAsHook>>,
}

impl FileHandleStore {
    pub fn new(
        layout: Arc<ExtensionStorageLayout>,
        fs: Arc<ConfinedFsCapability>,
        policy: ConfinedFsPolicy,
    ) -> Self {
        Self {
            layout,
            fs,
            policy,
            cache: RwLock::default(),
            bundle_dirs: RwLock::default(),
            move_locks: Mutex::default(),
            picker_hook: RwLock::default(),
            save_as_hook: RwLock::default(),
        }
    }
    pub fn set_picker_hook(&self, h: FilePickerHook) {
        *self.picker_hook.write() = Some(h);
    }
    pub fn set_save_as_hook(&self, h: SaveAsHook) {
        *self.save_as_hook.write() = Some(h);
    }
    pub fn register_bundle_dir(&self, ext_id: &str, dir: PathBuf) {
        self.bundle_dirs.write().insert(ext_id.to_owned(), dir);
    }
    fn grants_path(&self, ext: &str) -> PathBuf {
        self.layout
            .extensions_config_dir()
            .join(sanitize(ext))
            .join("file_grants.json")
    }
    pub fn list_grants(&self, ext: &str) -> Vec<FileHandleGrant> {
        if let Some(c) = self.cache.read().get(ext) {
            return c.clone();
        }
        let v: Vec<FileHandleGrant> = json_store::read(&self.grants_path(ext))
            .ok()
            .flatten()
            .unwrap_or_default();
        self.cache.write().insert(ext.to_owned(), v.clone());
        v
    }
    fn save_grants(&self, ext: &str, grants: &[FileHandleGrant]) -> Result<()> {
        json_store::write(&self.grants_path(ext), grants)?;
        self.cache.write().insert(ext.to_owned(), grants.to_vec());
        Ok(())
    }
    pub fn revoke(&self, ext: &str, id: &str) -> Result<bool> {
        let mut g = self.list_grants(ext);
        let n = g.len();
        g.retain(|x| x.id != id);
        if g.len() != n {
            self.save_grants(ext, &g)?;
            return Ok(true);
        }
        Ok(false)
    }
    pub fn clear_extension(&self, ext: &str) {
        self.cache.write().remove(ext);
        let p = self.grants_path(ext);
        if p.is_file()
            && let Err(e) = std::fs::remove_file(&p)
        {
            tracing::warn!(ext, "remove file_grants.json: {e}");
        }
    }
    pub fn issue_grant(
        &self,
        ext: &str,
        picked: &Path,
        d: &FilePickPermission,
    ) -> Result<FileHandleGrant> {
        let is_parent = d.grant == FileGrantTarget::Parent;
        let raw = if is_parent {
            picked.parent().context("no parent")?
        } else {
            picked
        };
        let check = |p: &Path| {
            if is_parent {
                validate_parent_dir(p, &self.fs, &self.policy)
            } else {
                self.fs.validate_root(p)
            }
        };
        check(raw)?;
        let canon = std::fs::canonicalize(raw)?;
        check(&canon)?;
        let mut grants = self.list_grants(ext);
        ensure!(grants.len() < MAX_GRANTS, "handle cap exceeded");
        let g = FileHandleGrant {
            id: uuid::Uuid::new_v4().simple().to_string(),
            ext_id: ext.to_owned(),
            path: canon,
            kind: if is_parent {
                FilePickKind::Folder
            } else {
                d.kind
            },
            access: d.access,
            purpose: d.purpose.clone(),
            is_parent_grant: is_parent,
            created_at_unix: irori_core::util::unix_now(),
        };
        grants.push(g.clone());
        self.save_grants(ext, &grants)?;
        Ok(g)
    }
    fn find_grant(&self, ext: &str, id: &str) -> Result<FileHandleGrant> {
        let g = self
            .list_grants(ext)
            .into_iter()
            .find(|x| x.id == id)
            .context("unknown handle")?;
        self.fs.validate_root(&g.path)?;
        Ok(g)
    }
    pub fn resolve_confined(
        &self,
        ext: &str,
        id: &str,
        rel: Option<&str>,
        allow_missing_leaf: bool,
    ) -> Result<(FileHandleGrant, PathBuf)> {
        let (g, rel) = (self.find_grant(ext, id)?, rel.unwrap_or("").trim());
        if rel.is_empty() {
            return Ok((g.clone(), g.path));
        }
        ensure!(g.kind == FilePickKind::Folder, "folder handle required");
        let mut segs = Vec::new();
        for c in Path::new(rel).components() {
            match c {
                Component::Normal(s) => segs.push(s),
                Component::CurDir => {}
                _ => bail!("traversal forbidden"),
            }
        }
        let mut cur = g.path.clone();
        for (i, seg) in segs.iter().enumerate() {
            cur.push(seg);
            match std::fs::symlink_metadata(&cur) {
                Ok(m) => ensure!(!m.file_type().is_symlink(), "symlink forbidden"),
                Err(e)
                    if e.kind() == std::io::ErrorKind::NotFound
                        && allow_missing_leaf
                        && i + 1 == segs.len() => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok((g, cur))
    }
    fn open_confined_file(&self, ext: &str, id: &str, rel: Option<&str>) -> Result<std::fs::File> {
        let (g, rel) = (self.find_grant(ext, id)?, rel.unwrap_or("").trim());
        let file = match g.kind {
            FilePickKind::Folder => {
                ensure!(!rel.is_empty(), "relative path required");
                ConfinedDir::open_root(&g.path)?.open_file(Path::new(rel))?
            }
            FilePickKind::File => {
                ensure!(rel.is_empty(), "folder handle required");
                let (p, n) = (
                    g.path.parent().context("no parent")?,
                    g.path.file_name().context("no name")?,
                );
                ConfinedDir::open_root(p)?.open_file(Path::new(n))?
            }
        };
        ensure!(file.metadata()?.is_file(), "not a regular file");
        Ok(file)
    }
    pub fn read_file_bounded(
        &self,
        ext: &str,
        h: &str,
        rel: Option<&str>,
        limit: u64,
    ) -> Result<Vec<u8>> {
        let f = self.open_confined_file(ext, h, rel)?;
        ensure!(f.metadata()?.len() <= limit, "file exceeds {limit} bytes");
        let mut buf = Vec::new();
        f.take(limit.saturating_add(1)).read_to_end(&mut buf)?;
        ensure!(buf.len() as u64 <= limit, "file exceeds {limit} bytes");
        Ok(buf)
    }
    pub(crate) fn read_asset_bytes(&self, ext: &str, rel: &str, limit: u64) -> Result<Vec<u8>> {
        let b = self
            .bundle_dirs
            .read()
            .get(ext)
            .cloned()
            .context("no bundle")?;
        Ok(ConfinedDir::open_root(&b.join("assets"))?.read_file_bounded(Path::new(rel), limit)?)
    }

    pub(crate) fn dispatch_op(
        &self,
        ext: &str,
        decls: &[FilePickPermission],
        method: &str,
        p: &Value,
        gesture: bool,
    ) -> Result<Value> {
        let s = |k: &str| p.get(k).and_then(Value::as_str);
        let req = |k: &str| s(k).with_context(|| format!("missing '{k}'"));
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        match method {
            "host.files.pick" => {
                let purp = req("purpose")?;
                let d = decls
                    .iter()
                    .find(|x| x.purpose == purp || x.id == purp)
                    .context("undeclared pick")?;
                let hook = self
                    .picker_hook
                    .read()
                    .clone()
                    .context("picker unavailable")?;
                let Some(picked) = hook(ext, d) else {
                    return Ok(json!({ "cancelled": true, "handle": null }));
                };
                let g = self.issue_grant(ext, &picked, d)?;
                let nm = |x: &Path| x.file_name().map(|o| o.to_string_lossy().into_owned());
                Ok(
                    json!({ "cancelled": false, "handle": g.id, "kind": g.kind, "access": g.access, "name": nm(&g.path), "picked_name": nm(&picked) }),
                )
            }
            "host.files.save_as" => self.op_save_as(ext, p),
            "host.files.read_text" => {
                let t = String::from_utf8(self.read_file_bounded(
                    ext,
                    req("handle")?,
                    s("rel"),
                    MAX_HANDLE_READ_BYTES as u64,
                )?)?;
                Ok(json!({ "text": t, "bytes": t.len() }))
            }
            "host.files.read_json" => Ok(
                json!({ "value": serde_json::from_slice::<Value>(&self.read_file_bounded(ext, req("handle")?, s("rel"), MAX_HANDLE_READ_BYTES as u64)?)? }),
            ),
            "host.files.read_bytes" => self.op_read_bytes(ext, req("handle")?, s("rel"), p, b64),
            "host.files.write_text" => {
                let text = req("text")?;
                ensure!(text.len() <= MAX_HANDLE_READ_BYTES, "write_text > 2 MiB");
                let (g, path) = self.resolve_confined(ext, req("handle")?, s("rel"), true)?;
                ensure!(g.access == FileAccess::ReadWrite, "read-write required");
                let exists = match std::fs::symlink_metadata(&path) {
                    Ok(m) => {
                        ensure!(
                            !m.file_type().is_symlink() && m.is_file(),
                            "not regular file"
                        );
                        true
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                    Err(e) => return Err(e.into()),
                };
                ensure!(!exists || gesture, "overwrite requires gesture");
                atomic_write(&path, text.as_bytes())?;
                Ok(json!({ "written": true, "bytes": text.len(), "overwrote": exists }))
            }
            "host.files.mkdir" => {
                let rel = req("rel")?;
                ensure!(!rel.trim().is_empty(), "rel required");
                let (g, path) = self.resolve_confined(ext, req("handle")?, Some(rel), true)?;
                ensure!(g.access == FileAccess::ReadWrite, "read-write required");
                let created = if path.exists() {
                    ensure!(std::fs::symlink_metadata(&path)?.is_dir(), "not dir");
                    false
                } else {
                    std::fs::create_dir(&path)?;
                    true
                };
                Ok(json!({ "created": created }))
            }
            "host.files.space" => {
                let (g, path) = self.resolve_confined(ext, req("handle")?, None, false)?;
                let d = if g.kind == FilePickKind::File {
                    path.parent().unwrap_or(&path)
                } else {
                    &path
                };
                Ok(
                    json!({ "available_bytes": fs4::available_space(d)?, "total_bytes": fs4::total_space(d)? }),
                )
            }
            "host.files.find_programs" => {
                let (g, root) = self.resolve_confined(ext, req("handle")?, None, false)?;
                ensure!(g.kind == FilePickKind::Folder, "folder handle required");
                let mut out = Vec::new();
                walk_programs(&root, &root, 0, &mut out)?;
                Ok(json!({ "programs": out }))
            }
            "host.files.trash" => {
                let (g, path) = self.resolve_confined(ext, req("handle")?, s("rel"), false)?;
                ensure!(
                    matches!(g.access, FileAccess::ReadWrite | FileAccess::ReadTrash)
                        && path != g.path,
                    "trash denied"
                );
                ensure!(irori_platform::trash::trash(&path)?, "trash unavailable");
                Ok(json!({ "trashed": true }))
            }
            "host.files.move_dir" => self.op_move_dir(
                ext,
                (req("from_handle")?, s("from_rel")),
                (req("to_handle")?, req("to_rel")?),
            ),
            m if m.starts_with("host.assets.") => {
                self.op_assets(ext, m, s("path").or(s("rel")), b64)
            }
            _ => bail!("unknown files method '{method}'"),
        }
    }

    fn op_save_as(&self, ext: &str, p: &Value) -> Result<Value> {
        let bytes = match p.get("base64").and_then(Value::as_str) {
            Some(b) => base64::engine::general_purpose::STANDARD.decode(b)?,
            None => p
                .get("text")
                .and_then(Value::as_str)
                .context("missing text")?
                .as_bytes()
                .to_vec(),
        };
        ensure!(bytes.len() <= MAX_SAVE_AS_BYTES, "save_as > 8 MiB");
        let hook = self
            .save_as_hook
            .read()
            .clone()
            .context("save dialog unavailable")?;
        let clean: String = p
            .get("suggested_name")
            .and_then(Value::as_str)
            .unwrap_or("export.txt")
            .chars()
            .filter(|c| !c.is_control() && !"/\\:*?\"<>|".contains(*c))
            .take(120)
            .collect();
        let leaf = clean.trim_matches('.').trim();
        let Some(dest) = hook(ext, if leaf.is_empty() { "export.txt" } else { leaf }) else {
            return Ok(json!({ "saved": false, "cancelled": true }));
        };
        self.fs.validate_root(dest.parent().context("no parent")?)?;
        ensure!(
            std::fs::symlink_metadata(&dest)
                .ok()
                .is_none_or(|m| !m.file_type().is_symlink()),
            "symlink"
        );
        atomic_write(&dest, &bytes)?;
        Ok(json!({ "saved": true, "cancelled": false, "bytes": bytes.len() }))
    }

    fn op_read_bytes(
        &self,
        ext: &str,
        h: &str,
        rel: Option<&str>,
        p: &Value,
        b64: impl Fn(&[u8]) -> String,
    ) -> Result<Value> {
        let (off, len) = (
            p.get("offset").and_then(Value::as_u64).unwrap_or(0),
            p.get("length").and_then(Value::as_u64).unwrap_or(65_536) as usize,
        );
        ensure!(
            (1..=MAX_HANDLE_READ_BYTES).contains(&len),
            "invalid read_bytes length"
        );
        let mut f = self.open_confined_file(ext, h, rel)?;
        let total = f.metadata()?.len();
        if off >= total {
            return Ok(
                json!({ "base64": "", "bytes": 0, "offset": off, "total_size": total, "eof": true }),
            );
        }
        f.seek(SeekFrom::Start(off))?;
        let mut buf = vec![0u8; (len as u64).min(total - off) as usize];
        f.read_exact(&mut buf)?;
        Ok(
            json!({ "base64": b64(&buf), "bytes": buf.len(), "offset": off, "total_size": total, "eof": off.saturating_add(buf.len() as u64) >= total }),
        )
    }

    fn op_move_dir(
        &self,
        ext: &str,
        (sh, srel): (&str, Option<&str>),
        (dh, drel): (&str, &str),
    ) -> Result<Value> {
        ensure!(!drel.trim().is_empty(), "destination required");
        let ((sg, src), (dg, dst)) = (
            self.resolve_confined(ext, sh, srel, false)?,
            self.resolve_confined(ext, dh, Some(drel), true)?,
        );
        ensure!(
            sg.access == FileAccess::ReadWrite
                && dg.access == FileAccess::ReadWrite
                && std::fs::symlink_metadata(&src)?.is_dir()
                && !dst.exists()
                && !dst.starts_with(&src),
            "invalid move_dir"
        );
        ensure!(
            self.move_locks.lock().insert(src.clone()),
            "move_dir active"
        );
        struct MoveUnlock<'a>(&'a Mutex<BTreeSet<PathBuf>>, PathBuf);
        impl Drop for MoveUnlock<'_> {
            fn drop(&mut self) {
                self.0.lock().remove(&self.1);
            }
        }
        let _unlock = MoveUnlock(&self.move_locks, src.clone());
        if std::fs::rename(&src, &dst).is_err() {
            if let Err(err) = copy_dir_rec(&src, &dst) {
                if dst.exists()
                    && let Err(rm) = irori_core_io::fs_guard::remove_dir_all(&dst)
                {
                    tracing::warn!("cleanup move_dir: {rm}");
                }
                return Err(err);
            }
            irori_core_io::fs_guard::remove_dir_all(&src)?;
        }
        let revoked = src == sg.path && sg.is_parent_grant && self.revoke(ext, sh)?;
        Ok(json!({ "moved": true, "revoked_source_handle": revoked }))
    }

    fn op_assets(
        &self,
        ext: &str,
        method: &str,
        rel: Option<&str>,
        b64: impl Fn(&[u8]) -> String,
    ) -> Result<Value> {
        let adir = self
            .bundle_dirs
            .read()
            .get(ext)
            .cloned()
            .context("no bundle")?
            .join("assets");
        if !adir.is_dir() {
            return if method == "host.assets.list" {
                Ok(json!({ "entries": [] }))
            } else {
                bail!("no assets/")
            };
        }
        let dir = ConfinedDir::open_root(&adir)?;
        if method == "host.assets.list" {
            let sub = match rel.map(str::trim).filter(|s| !s.is_empty()) {
                Some(r) => dir.open_dir(Path::new(r))?,
                None => dir,
            };
            let mut entries = Vec::new();
            for ent in std::fs::read_dir(sub.canonical_path())?.take(256) {
                let e = ent?;
                let ft = e.file_type()?;
                if !ft.is_symlink() {
                    entries.push(json!({ "name": e.file_name().to_string_lossy(), "is_file": ft.is_file(), "is_dir": ft.is_dir() }));
                }
            }
            return Ok(json!({ "entries": entries }));
        }
        let bytes = dir.read_file_bounded(
            Path::new(rel.context("path required")?),
            MAX_HANDLE_READ_BYTES as u64,
        )?;
        if method == "host.assets.read_text" {
            let t = String::from_utf8(bytes)?;
            Ok(json!({ "text": t, "bytes": t.len() }))
        } else {
            Ok(json!({ "base64": b64(&bytes), "bytes": bytes.len() }))
        }
    }
}

fn validate_parent_dir(
    dir: &Path,
    fs: &ConfinedFsCapability,
    policy: &ConfinedFsPolicy,
) -> Result<()> {
    fs.validate_root(dir)?;
    ensure!(
        dir.components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count()
            >= 2,
        "drive roots forbidden"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let (Ok(m), Some(p)) = (std::fs::symlink_metadata(dir), dir.parent())
            && let Ok(pm) = std::fs::symlink_metadata(p)
        {
            ensure!(m.dev() == pm.dev(), "mount points forbidden");
        }
    }
    let mut protected: Vec<PathBuf> = [
        dirs::download_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::picture_dir(),
        dirs::audio_dir(),
        dirs::video_dir(),
        dirs::public_dir(),
        dirs::config_dir(),
        dirs::data_dir(),
        dirs::data_local_dir(),
        dirs::cache_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    for home in [policy.home_dir.as_ref(), dirs::home_dir().as_ref()]
        .into_iter()
        .flatten()
    {
        protected.push(home.clone());
        protected.extend(
            "Downloads Desktop Documents Pictures Music Videos Public Templates"
                .split(' ')
                .map(|s| home.join(s)),
        );
    }
    let cand = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    for p in protected {
        let prot = std::fs::canonicalize(&p).unwrap_or(p);
        ensure!(
            cand != prot && !prot.starts_with(&cand),
            "grant: parent forbids $HOME/XDG/ancestors"
        );
    }
    Ok(())
}

fn atomic_write(dest: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(dest.parent().context("no parent")?)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dest).map_err(|e| e.error)?;
    Ok(())
}

fn is_candidate_prog(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let low = name.to_ascii_lowercase();
    if IGNORED_PROGS.split(' ').any(|b| low.contains(b)) {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(
        ext.as_deref(),
        Some("exe" | "appimage" | "sh" | "x86_64" | "bin" | "bat" | "cmd")
    ) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if ext.is_none()
            && std::fs::symlink_metadata(path)
                .ok()
                .is_some_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        {
            return true;
        }
    }
    false
}

fn walk_programs(root: &Path, dir: &Path, depth: usize, out: &mut Vec<Value>) -> Result<()> {
    if depth > 4 || out.len() >= MAX_PROGS {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        if out.len() >= MAX_PROGS {
            break;
        }
        let p = entry?.path();
        let m = std::fs::symlink_metadata(&p)?;
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_dir() {
            walk_programs(root, &p, depth + 1, out)?;
        } else if m.is_file()
            && is_candidate_prog(&p)
            && let Ok(rel) = p.strip_prefix(root)
        {
            out.push(
                json!({ "rel": rel.to_string_lossy().replace('\\', "/"), "size_bytes": m.len() }),
            );
        }
    }
    Ok(())
}

fn copy_dir_rec(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir(dst)?;
    for entry in std::fs::read_dir(src)? {
        let p = entry?.path();
        let m = std::fs::symlink_metadata(&p)?;
        ensure!(!m.file_type().is_symlink(), "symlinks forbidden");
        let target = dst.join(p.file_name().context("missing name")?);
        if m.is_dir() {
            copy_dir_rec(&p, &target)?;
        } else if m.is_file() {
            std::fs::copy(&p, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
