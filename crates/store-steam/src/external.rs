//! Optional, local-only Steam session observation. The log supplies hints,
//! never process-control authority. Validate against an installed game, the
//! running executable and its birth time. Never retain or log command lines.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::activity::{Observer, ObserverOptions, ProcessId};
use irori_core::fs_watch::{self, RecursiveMode, WatchGuard};
use irori_core::{GameId, GameInfo, Runner, host};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const TAIL: u64 = 1024 * 1024;
const MAX_HINTS: usize = 1024;

#[derive(Default)]
struct Cursor {
    offset: u64,
    anchor: Vec<u8>,
}

impl Cursor {
    /// Keep the last complete line boundary. Also check a short anchor
    /// before it, since a replacement file can be larger than the old one.
    fn read(&mut self, path: &Path) -> std::io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let end = file.seek(SeekFrom::End(0))?;
        let mut from = self.offset;
        if from > end {
            from = 0;
        }
        if from > 0 && !self.anchor.is_empty() {
            file.seek(SeekFrom::Start(
                from.saturating_sub(self.anchor.len() as u64),
            ))?;
            let mut check = vec![0; self.anchor.len()];
            file.read_exact(&mut check)?;
            if check != self.anchor {
                from = 0;
            }
        }
        let clipped = end.saturating_sub(from) > TAIL;
        if clipped {
            from = end.saturating_sub(TAIL);
        }
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.take(end.saturating_sub(from))
            .read_to_end(&mut bytes)?;
        let Some(last) = bytes.iter().rposition(|&b| b == b'\n') else {
            return Ok(vec![]);
        };
        bytes.truncate(last + 1);
        self.offset = from + bytes.len() as u64;
        self.anchor = bytes
            .get(bytes.len().saturating_sub(64)..)
            .unwrap_or_default()
            .to_vec();
        if clipped && let Some(first) = bytes.iter().position(|&b| b == b'\n') {
            bytes.drain(..=first);
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hint {
    app: u32,
    pid: u32,
    when: u64,
    ended: bool,
}

fn number(s: &str) -> Option<u32> {
    let value = s
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse::<u32>()
        .ok()?;
    (value > 0).then_some(value)
}

fn parse(line: &str, local_time: fn(&str) -> Option<u64>) -> Option<Hint> {
    let (stamp, rest) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    let when = local_time(stamp)?;
    let text = rest.trim_start();
    if let Some(removing) = text.strip_prefix("Removing process ") {
        let (pid, app) = removing.split_once(" for gameID ")?;
        return Some(Hint {
            app: number(app)?,
            pid: number(pid)?,
            when,
            ended: true,
        });
    }
    let (action, rest) = text.strip_prefix("Game process ")?.split_once(':')?;
    let ended = match action.trim() {
        "added" | "updated" => false,
        "removed" => true,
        _ => return None,
    };
    let (app, pid) = rest
        .trim_start()
        .strip_prefix("AppID ")?
        .rsplit_once("ProcID ")?;
    Some(Hint {
        app: number(app)?,
        pid: number(pid)?,
        when,
        ended,
    })
}

#[derive(Clone, Copy)]
struct Candidate {
    hint: Hint,
    /// Host PID (which can differ from the Steam sandbox's PID).
    verified: Option<ProcessId>,
    sandbox: bool,
}

impl Candidate {
    fn accepts(&self, id: ProcessId, folder: &str, exe: Option<&Path>, cmd: &[String]) -> bool {
        let born = id.started;
        if born == 0
            || self.verified.is_some_and(|p| p != id)
            || born > self.hint.when.saturating_add(1)
            || self.hint.when.saturating_sub(born) > 10
            || irori_core::exe_detect::auxiliary_process(exe, cmd)
        {
            return false;
        }
        super::watch::is_direct_install_program(folder, exe, cmd)
            || super::watch::runtime_target(folder, cmd)
    }
}

pub(super) struct SteamObserver {
    files: Vec<(PathBuf, Cursor, bool)>,
    installs: HashMap<u32, (GameId, String)>,
    candidates: HashMap<(u32, u32, bool), Candidate>,
    options: ObserverOptions,
    guard: Option<WatchGuard>,
    watched: HashSet<PathBuf>,
}

impl SteamObserver {
    pub(super) fn open(
        roots: Vec<PathBuf>,
        games: Vec<Arc<GameInfo>>,
        options: ObserverOptions,
    ) -> Option<Box<dyn Observer>> {
        let mut installs = HashMap::new();
        let mut ambiguous = HashSet::new();
        for game in games {
            if game.runner != Some(Runner::Steam) || game.is_dlc || !game.is_installed {
                continue;
            }
            if let Ok(app) = game.app_name.parse::<u32>()
                && let Some(i) = &game.install
                && !i.install_path.is_empty()
                && installs
                    .insert(app, (game.id(), i.install_path.clone()))
                    .is_some()
            {
                ambiguous.insert(app);
            }
        }
        installs.retain(|app, _| !ambiguous.contains(app));
        if installs.is_empty() {
            return None;
        }
        let wake = options.wake.clone();
        let guard = fs_watch::subscribe(move |event| {
            if matches!(
                event.kind,
                notify::EventKind::Modify(_)
                    | notify::EventKind::Create(_)
                    | notify::EventKind::Remove(_)
            ) && event.paths.iter().any(|p| {
                p.file_name()
                    .is_some_and(|n| n == "console_log.txt" || n == "logs")
            }) {
                wake.notify_one();
            }
        })
        .inspect_err(|e| tracing::debug!("Steam activity watcher unavailable: {e}"))
        .ok();
        let files = roots
            .into_iter()
            .map(|root| {
                let sandbox = root
                    .components()
                    .any(|c| c.as_os_str() == "com.valvesoftware.Steam");
                (
                    root.join("logs/console_log.txt"),
                    Cursor::default(),
                    sandbox,
                )
            })
            .collect();
        Some(Box::new(Self {
            files,
            installs,
            candidates: HashMap::new(),
            options,
            guard,
            watched: HashSet::new(),
        }))
    }

    fn ingest(&mut self) {
        for (path, cursor, sandbox) in &mut self.files {
            if let Some(guard) = self.guard.as_mut()
                && let Some(dir) = path.parent()
            {
                for folder in [dir.parent(), Some(dir)].into_iter().flatten() {
                    if !folder.is_dir() {
                        self.watched.remove(folder);
                        continue;
                    }
                    if !self.watched.contains(folder)
                        && guard.watch(folder, RecursiveMode::NonRecursive).is_ok()
                    {
                        self.watched.insert(folder.to_owned());
                    }
                }
            }
            let Ok(bytes) = cursor.read(path) else {
                continue;
            };
            for raw in bytes
                .split(|&b| b == b'\n')
                .filter(|line| line.len() <= 16384)
            {
                let Ok(line) = std::str::from_utf8(raw) else {
                    continue;
                };
                let Some(hint) = parse(line, self.options.local_time) else {
                    continue;
                };
                if !self.installs.contains_key(&hint.app) {
                    continue;
                }
                let key = (hint.app, hint.pid, *sandbox);
                if hint.ended {
                    self.candidates.remove(&key);
                } else {
                    if self.candidates.len() >= MAX_HINTS
                        && let Some(old) = self
                            .candidates
                            .iter()
                            .min_by_key(|(_, c)| c.hint.when)
                            .map(|(key, _)| *key)
                    {
                        self.candidates.remove(&old);
                    }
                    self.candidates.insert(
                        key,
                        Candidate {
                            hint,
                            verified: None,
                            sandbox: *sandbox,
                        },
                    );
                }
            }
        }
    }

    fn targets(&self) -> HashMap<u32, Vec<u32>> {
        let mut targets = HashMap::new();
        for candidate in self.candidates.values() {
            let id = candidate.hint.pid;
            if let Some(p) = candidate.verified {
                targets.entry(id).or_insert_with(Vec::new).push(p.pid);
            } else if !candidate.sandbox {
                targets.entry(id).or_insert_with(Vec::new).push(id);
            }
        }
        #[cfg(target_os = "linux")]
        if self
            .candidates
            .values()
            .any(|c| c.sandbox && c.verified.is_none())
        {
            // Only resolve namespace aliases on new sandbox log hints.
            let inner: HashSet<_> = self
                .candidates
                .values()
                .filter(|c| c.sandbox)
                .map(|c| c.hint.pid)
                .collect();
            if let Ok(dir) = std::fs::read_dir("/proc") {
                for proc in dir.flatten() {
                    let Some(pid) = proc
                        .file_name()
                        .to_str()
                        .and_then(|s| s.parse::<u32>().ok())
                    else {
                        continue;
                    };
                    let Ok(status) = std::fs::read_to_string(proc.path().join("status")) else {
                        continue;
                    };
                    if let Some(alias) = namespace_pid(&status)
                        && inner.contains(&alias)
                    {
                        targets.entry(alias).or_default().push(pid);
                    }
                }
            }
        }
        targets
    }
}

#[cfg(any(target_os = "linux", test))]
fn namespace_pid(status: &str) -> Option<u32> {
    let aliases = status
        .lines()
        .find_map(|line| line.strip_prefix("NSpid:"))?;
    aliases.split_whitespace().next_back()?.parse().ok()
}

impl Observer for SteamObserver {
    fn scan(&mut self, full: bool) -> Vec<(GameId, ProcessId)> {
        if full {
            irori_core::activity_metrics::count(|m| &m.steam_reads);
            self.ingest();
        } else {
            irori_core::activity_metrics::count(|m| &m.liveness_checks);
        }
        if self.candidates.is_empty() {
            return vec![];
        }
        let targets = self.targets();
        let ids: Vec<_> = targets.values().flatten().copied().collect();
        let mut matches = HashMap::new();
        if cfg!(target_os = "linux") && host::is_flatpak() {
            if let Ok(runtime) = tokio::runtime::Handle::try_current()
                && let Ok(list) = runtime.block_on(host::processes(Some(&ids)))
            {
                for p in list {
                    let args = p.args();
                    if args
                        .iter()
                        .any(|arg| irori_core::exe_detect::auxiliary_program(arg))
                    {
                        continue;
                    }
                    let id = ProcessId {
                        pid: p.pid,
                        started: p.started,
                    };
                    self.check(
                        id,
                        Some(Path::new(&p.command_line)),
                        &args,
                        &targets,
                        &mut matches,
                    );
                }
            }
        } else if let Ok(mut sys) = System::new() {
            let pids: Vec<_> = ids.iter().copied().map(Pid::from_u32).collect();
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&pids),
                true,
                ProcessRefreshKind::nothing()
                    .with_exe(UpdateKind::Always)
                    .with_cmd(UpdateKind::Always),
            );
            for (pid, p) in sys.processes() {
                if p.status() == sysinfo::ProcessStatus::Zombie {
                    continue;
                }
                let id = ProcessId {
                    pid: pid.as_u32(),
                    started: p.start_time(),
                };
                let exe = irori_core::process::resolve_process_exe(id.pid, p.exe());
                let cmd: Vec<_> = p
                    .cmd()
                    .iter()
                    .map(|s| s.to_string_lossy().into_owned())
                    .collect();
                self.check(id, exe.as_deref(), &cmd, &targets, &mut matches);
            }
        }
        let mut result = Vec::new();
        self.candidates.retain(|key, candidate| {
            let Some(Some(id)) = matches.get(key) else {
                return false;
            };
            let Some((game, _)) = self.installs.get(&candidate.hint.app) else {
                return false;
            };
            candidate.verified = Some(*id);
            result.push((game.clone(), *id));
            true
        });
        result
    }
}

impl SteamObserver {
    fn check(
        &self,
        id: ProcessId,
        exe: Option<&Path>,
        cmd: &[String],
        targets: &HashMap<u32, Vec<u32>>,
        matches: &mut HashMap<(u32, u32, bool), Option<ProcessId>>,
    ) {
        for (&key, c) in &self.candidates {
            if targets
                .get(&c.hint.pid)
                .is_some_and(|ids| ids.contains(&id.pid))
                && let Some((_, folder)) = self.installs.get(&c.hint.app)
                && c.accepts(id, folder, exe, cmd)
            {
                matches
                    .entry(key)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(id));
            }
        }
    }
}

#[cfg(test)]
#[path = "external_tests.rs"]
mod tests;
