//! Resolve Linux runtime aliases only for plausible library candidates.
//! No directory walks, shell execution, retained command lines or environment logs.
use super::*;
use std::io::Read as _;

#[derive(Default)]
pub(super) struct LinuxIndex {
    packages: HashMap<String, Vec<GameId>>,
    pub(super) engines: HashSet<String>,
    snaps: Index,
    folded: Index,
}

fn add(entries: &mut Vec<GameId>, game: &GameId) {
    if !entries.contains(game) {
        entries.push(game.clone());
    }
}

/// Preserve both the instance name and relative executable across Snap updates.
fn snap(path: &Path) -> Option<PathBuf> {
    let path = path
        .strip_prefix("/snap")
        .or_else(|_| path.strip_prefix("/var/lib/snapd/snap"))
        .ok()?;
    let mut parts = path.components();
    let app = parts.next()?.as_os_str().to_str()?;
    let rev = parts.next()?.as_os_str().to_str()?;
    if app == "bin"
        || (rev != "current" && rev.parse::<u64>().is_err())
        || parts.as_path().as_os_str().is_empty()
    {
        return None;
    }
    Some(Path::new(app).join(parts.as_path()))
}

fn folded(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}
impl LinuxIndex {
    pub(super) fn package_games(&self) -> impl Iterator<Item = &GameId> {
        self.packages.values().flatten()
    }
    pub(super) fn relevant(&self, exe: &Path) -> bool {
        ((!self.packages.is_empty() || !self.engines.is_empty()) && packaged(exe))
            || (!self.snaps.is_empty() && snap(exe).is_some_and(|p| self.snaps.contains_key(&p)))
    }
    pub(super) fn add_package(&mut self, package: &str, id: GameId) {
        add(self.packages.entry(package.to_owned()).or_default(), &id);
    }
    pub(super) fn add_program(&mut self, p: &Path, id: &GameId) {
        if let Some(alias) = snap(p) {
            add(self.snaps.entry(alias).or_default(), id);
        }
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
            add(self.folded.entry(folded(p)).or_default(), id);
        }
    }
    fn wine_game(&self, win: &str, prefix: Option<&Path>, cwd: Option<&Path>) -> Option<GameId> {
        let win = win.trim_matches('"').replace('\\', "/");
        let path = if let Some((drive, tail)) = win.split_once(":/") {
            if drive.len() != 1 || !drive.chars().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            let d = drive.to_ascii_lowercase();
            let mapped = prefix.and_then(|p| {
                p.join("dosdevices")
                    .join(format!("{d}:"))
                    .canonicalize()
                    .ok()
            });
            let base = match (mapped, d.as_str()) {
                (Some(p), _) => p,
                (None, "c") => prefix?.join("drive_c"),
                (None, "z") => PathBuf::from("/"),
                _ => return None,
            };
            if tail.starts_with('/')
                || (d == "c" && tail.split('/').next()?.eq_ignore_ascii_case("windows"))
            {
                return None;
            }
            base.join(tail)
        } else if Path::new(&win).is_absolute() {
            PathBuf::from(&win)
        } else {
            cwd?.join(&win)
        };
        if path
            .components()
            .any(|p| p == std::path::Component::ParentDir)
        {
            return None;
        }
        let mut key = folded(&path);
        if key.extension().is_none() {
            key.set_extension("exe");
        }
        single(self.folded.get(&key)?)
    }
}

fn packaged(exe: &Path) -> bool {
    exe.starts_with("/app") || exe.components().any(|c| c.as_os_str() == "flatpak")
}

/// Read only a bounded local procfs record. Extract the requested variable
/// and drop the buffer immediately. Do not treat truncated values as valid.
pub(crate) fn variable(pid: u32, key: &str) -> Option<String> {
    let mut data = Vec::new();
    std::fs::File::open(format!("/proc/{pid}/environ"))
        .ok()?
        .take(128 * 1024)
        .read_to_end(&mut data)
        .ok()?;
    data.split_inclusive(|&x| x == 0).find_map(|entry| {
        let value = entry
            .strip_suffix(&[0])?
            .strip_prefix(key.as_bytes())?
            .strip_prefix(b"=")?;
        std::str::from_utf8(value)
            .ok()
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    })
}
impl Programs {
    pub(super) fn linux_match(&self, pid: u32, exe: &Path, cmd: &[String]) -> Option<GameId> {
        if auxiliary_process(Some(exe), cmd) {
            return None;
        }
        if wine_loader(&exe.to_string_lossy()) {
            let first = cmd.first()?;
            let win = if wine_loader(first) {
                wine_program(cmd)?
            } else {
                first
            };
            let prefix = variable(pid, "WINEPREFIX")
                .map(PathBuf::from)
                .or_else(|| variable(pid, "HOME").map(|p| Path::new(&p).join(".wine")))
                .filter(|p| p.is_absolute());
            let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
            return self.linux.wine_game(win, prefix.as_deref(), cwd.as_deref());
        }
        if packaged(exe)
            && let Some(pkg) = variable(pid, "FLATPAK_ID")
        {
            if self.linux.engines.contains(&pkg) {
                // Require a known ROM even for a custom engine inside Flatpak.
                return self.identify_content(&name(exe), cmd);
            }
            if let Some(games) = self.linux.packages.get(&pkg) {
                if generic(&name(exe)) {
                    return None;
                }
                return single(games);
            }
        }
        if let Some(alias) = snap(exe)
            && let Some(ids) = self.linux.snaps.get(&alias)
        {
            return single(ids);
        }
        self.identify(exe, cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_drive_case_cwd_and_collision() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path();
        let root = prefix.join("drive_c/Games");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(prefix.join("dosdevices")).unwrap();
        std::os::unix::fs::symlink(&root, prefix.join("dosdevices/d:")).unwrap();
        let id = GameId::new(Runner::Gog, "1");
        let mut idx = LinuxIndex::default();
        idx.add_program(&root.join("Game.exe"), &id);
        for path in [r"C:\Games\game.EXE", r"D:\Game.exe", "game"] {
            assert_eq!(
                idx.wine_game(path, Some(prefix), Some(&root)),
                Some(id.clone())
            );
        }
        assert!(
            idx.wine_game(r"C:\Games\Game.exe", Some(&root), None)
                .is_none()
        );
        idx.add_program(&root.join("game.EXE"), &GameId::new(Runner::Gog, "2"));
        assert!(idx.wine_game("Game", None, Some(&root)).is_none());
    }
    #[test]
    fn snap_keeps_app_and_binary_across_revisions() {
        let path = snap(Path::new("/snap/a/current/bin/game"));
        assert_eq!(path, snap(Path::new("/var/lib/snapd/snap/a/34/bin/game")));
        assert_ne!(path, snap(Path::new("/snap/b/34/bin/game")));
        assert_ne!(path, snap(Path::new("/snap/a/34/bin/launcher")));
        assert!(snap(Path::new("/snap/bin/a")).is_none());
    }
}
