//! Opt-in discovery outside Steam. Build an index once per library or
//! launch-setting revision. An event can request a new snapshot, but an
//! idle observer never polls. Only matching program paths or identified
//! emulator content qualify. There are no process control operations here.

use irori_core::activity::{Observer, ProcessId};
use irori_core::exe_detect::{auxiliary_process, auxiliary_program, wine_loader, wine_program};
use irori_core::{GameId, GameInfo, Runner};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tokio::sync::Notify;

type Index = HashMap<PathBuf, Vec<GameId>>;

#[derive(Default)]
pub struct Programs {
    games: Index,
    content: Index,
    filenames: HashSet<String>,
    scummvm: HashMap<String, Vec<GameId>>,
    active: HashMap<u32, (u64, GameId)>,
    #[cfg(target_os = "linux")]
    window_events: Option<tokio::sync::oneshot::Sender<()>>,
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
    /// Call on a blocking worker. Ambiguous paths stay in the index so
    /// hiding or excluding one copy cannot misattribute it to another.
    pub fn build<'a>(
        games: impl Iterator<Item = &'a Arc<GameInfo>>,
        mut chosen: impl FnMut(&GameId) -> Option<String>,
        wake: Arc<Notify>,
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
        if index.games.is_empty() && index.content.is_empty() && index.scummvm.is_empty() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            index.window_events = window_events(wake)
                .inspect_err(|e| tracing::debug!("external activity on activation only: {e:#}"))
                .ok();
        }
        #[cfg(not(target_os = "linux"))]
        drop(wake);
        Some(Box::new(index))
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
                self.filenames
                    .insert(file.to_string_lossy().to_ascii_lowercase());
            }
            let games = index.entry(normalized(&p)).or_default();
            if !games.contains(&id) {
                games.push(id.clone());
            }
        }
    }

    fn identify(&self, exe: &Path, cmd: &[String]) -> Option<GameId> {
        if auxiliary_process(Some(exe), cmd) {
            return None;
        }
        let stem = name(exe);
        if emulator(&stem) {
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
            return found;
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
        (emulator(&stem) && (!self.content.is_empty() || !self.scummvm.is_empty()))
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
    fn scan(&mut self, full: bool) -> Vec<(GameId, ProcessId)> {
        if !full && self.active.is_empty() {
            return vec![];
        }
        if full {
            irori_core::activity_metrics::count(|m| &m.program_scans);
        } else {
            irori_core::activity_metrics::count(|m| &m.liveness_checks);
        }
        let Ok(mut sys) = System::new() else {
            return vec![];
        };
        let pids: Vec<_> = self.active.keys().copied().map(Pid::from_u32).collect();
        sys.refresh_processes_specifics(
            if full {
                ProcessesToUpdate::All
            } else {
                ProcessesToUpdate::Some(&pids)
            },
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        let subset: Vec<_> = sys
            .processes()
            .iter()
            .filter_map(|(pid, p)| {
                let program = irori_core::process::resolve_process_exe(pid.as_u32(), p.exe())?;
                (p.status() != sysinfo::ProcessStatus::Zombie && self.relevant(&program))
                    .then_some(*pid)
            })
            .collect();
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
            if let Some(game) = self.identify(&exe, &cmd) {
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
                    Err(_) => return,
                }
            }
            if changed {
                wake.notify_one();
            }
            tokio::select! {
                _=&mut done=>return,
                result=ready.readable()=>if result.is_err(){return;},
            }
        }
    });
    Ok(tx)
}

#[cfg(test)]
#[path = "external_tests.rs"]
mod tests;
