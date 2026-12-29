//! Local discovery outside Steam. Build an index once per library or
//! launch-setting revision. An event can request a new snapshot, but a
//! healthy idle observer never polls. Only matching program paths or identified
//! emulator content qualify. There are no process control operations here.

use irori_core::activity::{Observer, ProcessId};
use irori_core::exe_detect::{auxiliary_process, auxiliary_program, wine_loader, wine_program};
use irori_core::{GameId, GameInfo, Runner};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tokio::sync::Notify;

#[cfg(target_os = "linux")]
mod files;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::variable as linux_process_variable;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::NativeSignals;

type Index = HashMap<PathBuf, Vec<GameId>>;

#[derive(Default)]
pub struct Programs {
    games: Index,
    pending: Vec<u32>,
    // One recovery interval only. Never skip an active PID or a changed
    // executable. Normal event-driven discovery always bypasses this cache.
    negatives: HashMap<u32, (u64, PathBuf)>,
    recovery: bool,
    engines: HashSet<PathBuf>,
    #[cfg(target_os = "linux")]
    linux: linux::LinuxIndex,
    #[cfg(target_os = "linux")]
    files: files::LaunchFiles,
    content: Index,
    filenames: HashSet<String>,
    scummvm: HashMap<String, Vec<GameId>>,
    active: HashMap<u32, (u64, GameId)>,
    #[cfg(target_os = "linux")]
    window_events: Option<tokio::sync::oneshot::Sender<()>>,
    #[cfg(target_os = "linux")]
    wayland_events: Option<tokio::sync::oneshot::Sender<()>>,
    #[cfg(target_os = "linux")]
    wake: Option<Arc<Notify>>,
    #[cfg(target_os = "linux")]
    wayland: bool,
}

fn normalized(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

// Do not canonicalize arbitrary process arguments. Compare them with
// existing keys. Library paths are resolved when building the index.
fn absolute(arg: &str) -> Option<PathBuf> {
    let arg = arg.trim().trim_matches('"');
    #[cfg(not(windows))]
    let translated;
    #[cfg(not(windows))]
    let arg = if arg.starts_with("Z:\\") || arg.starts_with("z:\\") {
        translated = arg.get(2..)?.replace('\\', "/");
        &translated
    } else {
        arg
    };
    let path = Path::new(arg);
    path.is_absolute().then(|| normalized(path))
}

fn single(games: &[GameId]) -> Option<GameId> {
    if let [game] = games {
        Some(game.clone())
    } else {
        None
    }
}

fn emulator(name: &str) -> bool {
    matches!(
        name,
        "retroarch"
            | "dolphin"
            | "dolphin-emu"
            | "pcsx2"
            | "pcsx2-qt"
            | "duckstation"
            | "duckstation-qt"
            | "duckstation-qt-x64-release"
            | "rpcs3"
            | "ppsspp"
            | "ppssppwindows64"
            | "cemu"
            | "yuzu"
            | "ryujinx"
            | "suyu"
            | "eden"
            | "azahar"
            | "citra"
            | "citra-qt"
            | "mgba"
            | "mgba-qt"
            | "snes9x"
            | "snes9x-gtk"
            | "melonds"
            | "desmume"
            | "mame"
            | "mednafen"
            | "xemu"
            | "xenia"
            | "xenia_canary"
            | "flycast"
            | "vita3k"
            | "scummvm"
            | "dosbox"
            | "dosbox-x"
            | "dosbox-staging"
            | "ares"
            | "bsnes"
            | "mesen"
    )
}

fn name(exe: &Path) -> String {
    exe.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn generic(name: &str) -> bool {
    matches!(
        name,
        "steam"
            | "steamwebhelper"
            | "reaper"
            | "proton"
            | "wineserver"
            | "wine"
            | "wine64"
            | "epicgameslauncher"
            | "battle.net"
            | "galaxyclient"
            | "eadesktop"
            | "ubisoftconnect"
            | "java"
            | "javaw"
            | "python"
            | "python3"
            | "bash"
            | "cmd"
            | "sh"
            | "powershell"
            | "flatpak"
            | "bwrap"
            | "env"
            | "irori"
    )
}

impl Programs {
    fn candidates(&self) -> impl Iterator<Item = &GameId> {
        let games = self
            .games
            .values()
            .chain(self.content.values())
            .chain(self.scummvm.values())
            .flatten();
        #[cfg(target_os = "linux")]
        let games = games.chain(self.linux.package_games());
        games
    }

    /// Call on a blocking worker. Ambiguous paths stay in the index so
    /// hiding or excluding one copy cannot misattribute it to another.
    pub fn build<'a>(
        games: impl Iterator<Item = &'a Arc<GameInfo>>,
        mut chosen: impl FnMut(&GameId) -> Option<String>,
        mut allowed: impl FnMut(&GameId) -> bool,
        wake: Arc<Notify>,
        engines: impl FnOnce() -> (Vec<PathBuf>, Vec<String>),
    ) -> Option<Box<dyn Observer>> {
        let mut index = Self::default();
        for game in games {
            if game.runner_ref() == &Runner::Steam
                || !game.is_installed
                || game.is_dlc
                || game.browser_url.is_some()
            {
                continue;
            }
            #[cfg(target_os = "linux")]
            if let Some(package) = game.flatpak_app_id.as_deref().filter(|p| !p.is_empty()) {
                index.linux.add_package(package, game.id());
            }
            let Some(install) = &game.install else {
                continue;
            };
            let id = game.id();
            let rom = id.runner == Runner::Emulation;
            if rom
                && let Some(target) = &install.scummvm_target
                && !target.is_empty()
            {
                index
                    .scummvm
                    .entry(target.clone())
                    .or_default()
                    .push(id.clone());
            }
            let selected = (!rom)
                .then(|| chosen(&id))
                .flatten()
                .filter(|s| !s.trim().is_empty());
            if selected.is_none() && install.executable_ambiguous && !install.executable_user_chosen
            {
                continue;
            }
            let raw = selected
                .as_deref()
                .unwrap_or(&install.executable)
                .trim()
                .trim_matches('"');
            if raw.is_empty() {
                continue;
            }
            let path = absolute(raw)
                .unwrap_or_else(|| Path::new(&install.install_path).join(raw.replace('\\', "/")));
            index.add(id, &path, rom);
        }
        // Keep excluded entries for disambiguation, but don't start an
        // observer or load emulator settings solely for excluded titles.
        if !index.candidates().any(&mut allowed) {
            return None;
        }
        if !index.content.is_empty() || !index.scummvm.is_empty() {
            let (programs, packages) = engines();
            for path in programs {
                if !path.is_absolute() || generic(&name(&path)) || !path.is_file() {
                    continue;
                }
                for p in std::iter::once(path.clone()).chain(path.canonicalize().ok()) {
                    if generic(&name(&p)) {
                        continue;
                    }
                    index.engines.insert(normalized(&p));
                }
            }
            #[cfg(target_os = "linux")]
            index.linux.engines.extend(packages);
            #[cfg(not(target_os = "linux"))]
            drop(packages);
        }
        #[cfg(target_os = "linux")]
        {
            index.files = files::LaunchFiles::collect(&index, allowed);
            index.wake = Some(wake);
            index.wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
                || std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland");
            index.arm();
        }
        #[cfg(not(target_os = "linux"))]
        drop(wake);
        Some(Box::new(index))
    }

    #[cfg(target_os = "linux")]
    fn arm(&mut self) {
        let Some(wake) = self.wake.as_ref() else {
            return;
        };
        self.files.arm(wake);
        if std::env::var_os("DISPLAY").is_some()
            && self.window_events.as_ref().is_none_or(|s| s.is_closed())
        {
            self.window_events = window_events(wake.clone()).ok();
        }
        if self.wayland && self.wayland_events.as_ref().is_none_or(|s| s.is_closed()) {
            self.wayland_events = wayland::listen(wake.clone()).ok();
        }
    }

    fn add(&mut self, id: GameId, path: &Path, rom: bool) {
        if !path.is_absolute()
            || !path.is_file()
            || (!rom && auxiliary_program(&path.to_string_lossy()))
        {
            return;
        }
        let index = if rom {
            &mut self.content
        } else {
            &mut self.games
        };
        for p in std::iter::once(path.to_owned()).chain(path.canonicalize().ok()) {
            if !rom && let Some(file) = p.file_name() {
                #[cfg(target_os = "linux")]
                self.linux.add_program(&p, &id);
                self.filenames
                    .insert(file.to_string_lossy().to_ascii_lowercase());
            }
            let games = index.entry(normalized(&p)).or_default();
            if !games.contains(&id) {
                games.push(id.clone());
            }
        }
    }

    fn identify_content(&self, stem: &str, cmd: &[String]) -> Option<GameId> {
        let mut found = None;
        for arg in cmd.iter().skip(1) {
            let path = arg
                .strip_prefix("--exec=")
                .or_else(|| arg.strip_prefix("--rom="))
                .unwrap_or(arg);
            let games = if stem == "scummvm" && !arg.starts_with('-') {
                self.scummvm.get(arg)
            } else {
                absolute(path).and_then(|p| self.content.get(&p))
            };
            if let Some(games) = games {
                let game = single(games)?;
                if found.as_ref().is_some_and(|prev| prev != &game) {
                    return None;
                }
                found = Some(game);
            }
        }
        found
    }

    fn identify(&self, exe: &Path, cmd: &[String]) -> Option<GameId> {
        if auxiliary_process(Some(exe), cmd) {
            return None;
        }
        let stem = name(exe);
        if emulator(&stem) || self.engines.contains(&normalized(exe)) {
            return self.identify_content(&stem, cmd);
        }
        let target = if wine_loader(&exe.to_string_lossy()) {
            let first = cmd.first()?;
            let win = if wine_loader(first) {
                wine_program(cmd)?
            } else {
                first
            };
            absolute(win)?
        } else if matches!(stem.as_str(), "java" | "javaw") {
            let mut args = cmd.iter().skip(1);
            args.find(|arg| *arg == "-jar")?;
            absolute(args.next()?)?
        } else if matches!(stem.as_str(), "bash" | "sh" | "python3" | "python") {
            absolute(cmd.get(1)?)?
        } else {
            if generic(&stem) {
                return None;
            }
            normalized(exe)
        };
        let choices = self.games.get(&target)?;
        if let Some(only) = single(choices) {
            return Some(only);
        }
        // A shared executable alone could refer to either library copy.
        let mut apps = cmd.iter().filter_map(|a| a.strip_prefix("-epicapp="));
        let app = apps.next()?;
        if apps.next().is_some() {
            return None;
        }
        let mut hits = choices
            .iter()
            .filter(|g| g.runner == Runner::Legendary && g.app_name.as_ref() == app);
        let hit = hits.next()?;
        hits.next().is_none().then(|| hit.clone())
    }

    fn relevant(&self, exe: &Path) -> bool {
        let stem = name(exe);
        #[cfg(target_os = "linux")]
        if self.linux.relevant(exe) {
            return true;
        }
        self.engines.contains(&normalized(exe))
            || (emulator(&stem) && (!self.content.is_empty() || !self.scummvm.is_empty()))
            || wine_loader(&exe.to_string_lossy())
            || matches!(
                stem.as_str(),
                "java" | "javaw" | "bash" | "sh" | "python" | "python3"
            )
            || exe.file_name().is_some_and(|n| {
                self.filenames
                    .contains(&n.to_string_lossy().to_ascii_lowercase())
            })
    }
}

impl Observer for Programs {
    #[cfg(target_os = "linux")]
    fn degraded(&self) -> bool {
        let channel = if self.wayland {
            &self.wayland_events
        } else {
            &self.window_events
        };
        self.files.degraded() || channel.as_ref().is_none_or(|s| s.is_closed())
    }
    // Window events alone cannot discover processes that never create one.
    #[cfg(not(target_os = "linux"))]
    fn degraded(&self) -> bool {
        true
    }

    fn recover(&mut self) -> Vec<(GameId, ProcessId)> {
        #[cfg(target_os = "linux")]
        if self.degraded() {
            self.arm();
        }
        self.recovery = true;
        self.scan(true)
    }

    fn signal(&mut self, targets: &[u32]) -> Vec<(GameId, ProcessId)> {
        self.pending.extend_from_slice(targets);
        self.scan(targets.is_empty())
    }

    fn scan(&mut self, full: bool) -> Vec<(GameId, ProcessId)> {
        if !full && self.active.is_empty() && self.pending.is_empty() {
            return vec![];
        }
        if full {
            irori_core::activity_metrics::count(|m| &m.program_scans);
        } else {
            irori_core::activity_metrics::count(|m| &m.liveness_checks);
        }
        let recovering = std::mem::take(&mut self.recovery);
        let Ok(mut sys) = System::new() else {
            return vec![];
        };
        let pids: Vec<_> = self
            .active
            .keys()
            .copied()
            .chain(self.pending.drain(..))
            .map(Pid::from_u32)
            .collect();
        sys.refresh_processes_specifics(
            if full {
                ProcessesToUpdate::All
            } else {
                ProcessesToUpdate::Some(&pids)
            },
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        let mut negative = HashMap::new();
        let subset: Vec<_> = sys
            .processes()
            .iter()
            .filter_map(|(pid, p)| {
                let program = irori_core::process::resolve_process_exe(pid.as_u32(), p.exe())?;
                if p.status() == sysinfo::ProcessStatus::Zombie {
                    return None;
                }
                let raw = pid.as_u32();
                if recovering
                    && !self.active.contains_key(&raw)
                    && self.negatives.get(&raw).is_some_and(|(born, exe)| {
                        *born == p.start_time() && exe == program.as_ref()
                    })
                {
                    return None;
                }
                if !self.relevant(&program) {
                    if recovering && negative.len() < 8192 {
                        negative.insert(raw, (p.start_time(), program.into_owned()));
                    }
                    return None;
                }
                Some(*pid)
            })
            .collect();
        if full {
            self.negatives = negative;
        }
        if !subset.is_empty() {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&subset),
                true,
                ProcessRefreshKind::nothing()
                    .with_cmd(UpdateKind::Always)
                    .with_exe(UpdateKind::Always),
            );
        }
        let mut next = HashMap::new();
        let mut out = Vec::new();
        for pid in subset {
            let Some(p) = sys.process(pid) else {
                continue;
            };
            let id = ProcessId {
                pid: pid.as_u32(),
                started: p.start_time(),
            };
            if id.started == 0
                || self
                    .active
                    .get(&id.pid)
                    .is_some_and(|(born, _)| *born != id.started)
            {
                continue;
            }
            let Some(exe) = irori_core::process::resolve_process_exe(id.pid, p.exe()) else {
                continue;
            };
            let cmd: Vec<_> = p
                .cmd()
                .iter()
                .take(256)
                .map(|s| s.to_string_lossy().into_owned())
                .collect();
            #[cfg(target_os = "linux")]
            let game = self.linux_match(id.pid, &exe, &cmd);
            #[cfg(not(target_os = "linux"))]
            let game = self.identify(&exe, &cmd);
            if let Some(game) = game {
                next.insert(id.pid, (id.started, game.clone()));
                out.push((game, id));
            }
        }
        self.active = next;
        out
    }
}

#[cfg(target_os = "linux")]
fn window_events(wake: Arc<Notify>) -> anyhow::Result<tokio::sync::oneshot::Sender<()>> {
    use anyhow::Context as _;
    use std::os::fd::AsFd as _;
    use x11rb::connection::Connection as _;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt as _, EventMask};

    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots.get(screen).context("no X screen")?.root;
    let clients = conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
    conn.change_window_attributes(
        root,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?
    .check()?;
    conn.flush()?;
    let ready = async_io::Async::new_nonblocking(conn.stream().as_fd().try_clone_to_owned()?)?;
    let (tx, mut done) = tokio::sync::oneshot::channel::<()>();
    irori_core::task::spawn(async move {
        loop {
            let mut changed = false;
            loop {
                match conn.poll_for_event() {
                    Ok(Some(Event::PropertyNotify(event))) if event.atom == clients => {
                        changed = true
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => {
                        done.close();
                        wake.notify_one();
                        return;
                    }
                }
            }
            if changed {
                wake.notify_one();
            }
            tokio::select! {
                _=&mut done=>return,
                result=ready.readable()=>if result.is_err(){done.close(); wake.notify_one(); return;},
            }
        }
    });
    Ok(tx)
}

#[cfg(test)]
#[path = "external_tests.rs"]
mod tests;
