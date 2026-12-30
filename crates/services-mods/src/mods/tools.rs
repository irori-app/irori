//! External modding tools (Pandora, PGPatcher, DynDOLOD, xEdit, BodySlide,
//! custom `.exe`) run inside the game's Wine or Steam Proton prefix while
//! mods are deployed, with prefix runtime checks and `.written/` output
//! promotion.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::{CancellationToken, CommandSpec};
use irori_core::{Event, GameId, InstallPlatform, Paths, Runner};
use irori_mods::{ModLibrary, ModTool};
use irori_runtime::Target;
use irori_services::games::TrackedToolHost as _;

use crate::Svc;

use super::lock_for;

/// Prefix runtime health for one configured [`ModTool`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModToolPrefixStatus {
    /// Whether the game's Wine or Steam Proton prefix exists on disk.
    pub prefix_exists: bool,
    /// True when the game uses Steam's Proton compatdata prefix on Linux.
    pub is_steam: bool,
    /// Required winetricks/protontricks verbs for this tool.
    pub required_verbs: Vec<String>,
    /// Required verbs not yet detected in the prefix.
    pub missing_verbs: Vec<String>,
    /// True when Steam needs `protontricks` and it is not installed on the host.
    pub protontricks_missing: bool,
}

impl ModToolPrefixStatus {
    /// True when the prefix is ready to launch the tool without installing runtimes.
    pub fn is_ready(&self) -> bool {
        self.prefix_exists && self.missing_verbs.is_empty() && !self.protontricks_missing
    }
}

impl Svc<'_> {
    /// Create or update an external modding tool for `id`.
    pub async fn save_mod_tool(&self, id: &GameId, mut tool: ModTool) -> Result<ModTool> {
        self.mod_game_idle(id)?;
        tool.name = tool.name.trim().to_string();
        tool.executable = tool.executable.trim().to_string();
        if tool.name.is_empty() {
            tool.name = tool.preset.default_name().to_string();
        }
        if tool.executable.is_empty() {
            bail!("select the tool executable before saving");
        }
        if let Some(dir) = tool.working_dir.as_mut() {
            let trimmed = dir.trim().to_string();
            if trimmed.is_empty() {
                tool.working_dir = None;
            } else {
                *dir = trimmed;
            }
        }
        if tool.id.trim().is_empty() {
            let suffix = uuid::Uuid::new_v4().simple().to_string();
            tool.id = format!("tool-{}", suffix.get(..8).unwrap_or(&suffix));
        }
        let saved = tool.clone();
        self.edit_mods(id, move |list| {
            if let Some(existing) = list.tools.iter_mut().find(|t| t.id == tool.id) {
                *existing = tool;
            } else {
                list.tools.push(tool);
            }
            true
        })
        .await?;
        Ok(saved)
    }

    /// Remove a configured external modding tool from `id`.
    pub async fn remove_mod_tool(&self, id: &GameId, tool_id: &str) -> Result<()> {
        self.mod_game_idle(id)?;
        self.edit_mods(id, |list| {
            let before = list.tools.len();
            list.tools.retain(|t| t.id != tool_id);
            list.tools.len() != before
        })
        .await
    }

    /// Inspect the game's Wine or Steam Proton prefix for runtime verbs
    /// required by `tool_id` (on-demand; never runs automatically on idle).
    pub async fn check_mod_tool_prefix(
        &self,
        id: &GameId,
        tool_id: &str,
    ) -> Result<ModToolPrefixStatus> {
        let (game, game_dir) = self.mod_game(id)?;
        let lib = ModLibrary::for_game(id);
        let tid = tool_id.to_string();
        let tool = self
            .spawn_blocking(move || -> Result<ModTool> {
                let list = lib.load()?;
                list.tools
                    .into_iter()
                    .find(|t| t.id == tid)
                    .context("mod tool not found")
            })
            .await??;

        if cfg!(windows) {
            return Ok(ModToolPrefixStatus {
                prefix_exists: true,
                is_steam: false,
                required_verbs: Vec::new(),
                missing_verbs: Vec::new(),
                protontricks_missing: false,
            });
        }

        let required = tool.effective_verbs();
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let is_steam = id.runner == Runner::Steam && cfg!(target_os = "linux");
        let (prefix_dir, protontricks_missing) = if is_steam {
            let steam_dir = irori_runtime::locations::steam_path(&app);
            let candidates = irori_runtime::protontricks::prefix_candidates(
                Some(&game_dir),
                &steam_dir,
                &id.app_name,
            );
            let found = candidates.into_iter().find(|p| p.is_dir());
            let pt_missing = self
                .spawn_blocking(|| irori_runtime::protontricks::command().is_none())
                .await?;
            (found, pt_missing)
        } else {
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            (prefix.is_dir().then_some(prefix), false)
        };

        let Some(prefix) = prefix_dir else {
            return Ok(ModToolPrefixStatus {
                prefix_exists: false,
                is_steam,
                missing_verbs: required.clone(),
                required_verbs: required,
                protontricks_missing,
            });
        };

        let missing = missing_verbs_in_prefix(&prefix, &required).await;
        Ok(ModToolPrefixStatus {
            prefix_exists: true,
            is_steam,
            required_verbs: required,
            missing_verbs: missing,
            protontricks_missing,
        })
    }

    /// Install missing runtime verbs (e.g. `dotnetdesktop8`, `vcrun2022`) into
    /// the game's Wine or Steam Proton prefix.
    pub async fn install_mod_tool_runtimes(&self, id: &GameId, verbs: Vec<String>) -> Result<()> {
        if verbs.is_empty() || cfg!(windows) {
            return Ok(());
        }
        if self.is_running(id) || self.statuses.is_busy(id) {
            bail!("wait for the current operation to finish first");
        }
        if id.runner == Runner::Steam && cfg!(target_os = "linux") {
            self.protontricks(id, verbs).await?;
        } else {
            self.winetricks(id, verbs).await?;
        }
        self.mods_changed(id);
        Ok(())
    }

    /// Deploy `id`'s enabled mods, run `tool_id` inside the game's prefix (or
    /// natively on Windows), and automatically restore mods + emit
    /// [`Event::ModToolFinished`] once the tool and prefix exit.
    pub async fn run_mod_tool(&self, id: &GameId, tool_id: &str) -> Result<()> {
        if self.is_running(id) || self.statuses.is_busy(id) {
            bail!("another operation or game is already running");
        }
        let (game, game_dir) = self.mod_game_idle(id)?;
        let lib = ModLibrary::for_game(id);
        let tid = tool_id.to_string();
        let (tool, written_before) = self
            .spawn_blocking(move || -> Result<(ModTool, usize)> {
                let list = lib.load()?;
                let tool = list
                    .tools
                    .into_iter()
                    .find(|t| t.id == tid)
                    .context("mod tool not found")?;
                Ok((tool, lib.written_files()))
            })
            .await??;

        let exe_path = resolve_tool_path(&game_dir, &tool.executable);
        if !exe_path.is_file() {
            bail!("tool executable was not found at {}", exe_path.display());
        }
        let work_dir = tool
            .working_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| resolve_tool_path(&game_dir, s))
            .or_else(|| exe_path.parent().map(Path::to_path_buf));

        let log_file = Paths::get().game_log_file(id);
        let applied = self.apply_mods(id, &game, &log_file).await?;

        let launch_res = self
            .spawn_mod_tool_process(ToolLaunchCtx {
                id,
                game: &game,
                game_dir: &game_dir,
                tool: &tool,
                exe_path: &exe_path,
                work_dir: work_dir.as_deref(),
                applied,
                written_before,
            })
            .await;

        if let Err(err) = launch_res {
            if applied {
                self.restore_mods(id, &game.title).await;
            }
            return Err(err);
        }
        Ok(())
    }

    async fn spawn_mod_tool_process(&self, ctx: ToolLaunchCtx<'_>) -> Result<()> {
        let ToolLaunchCtx {
            id,
            game,
            game_dir,
            tool,
            exe_path,
            work_dir,
            applied,
            written_before,
        } = ctx;
        let b_done = self.0.clone();
        let id_done = id.clone();
        let title_done = game.title.clone();
        let tool_name = tool.name.clone();
        let after_exit = async move {
            if applied {
                Svc(&b_done).restore_mods(&id_done, &title_done).await;
            }
            let lib = ModLibrary::for_game(&id_done);
            let written_after = b_done
                .spawn_blocking(move || lib.written_files())
                .await
                .unwrap_or(0);
            let written_delta = written_after.saturating_sub(written_before);
            b_done.bus.emit(Event::ModToolFinished {
                id: id_done,
                tool_name,
                written_delta,
            });
        };

        let settings = self.settings.game(id);
        if cfg!(windows) {
            let mut spec = CommandSpec::new(exe_path).args(tool.args.clone());
            if let Some(dir) = work_dir {
                spec.cwd = Some(dir.to_path_buf());
            }
            self.0
                .spawn_tracked_tool(id, spec, None, Some(Box::pin(after_exit)))?;
            return Ok(());
        }

        let app = self.settings.app();
        if id.runner == Runner::Steam && cfg!(target_os = "linux") {
            let steam_dir = irori_runtime::locations::steam_path(&app);
            let candidates = irori_runtime::protontricks::prefix_candidates(
                Some(game_dir),
                &steam_dir,
                &id.app_name,
            );
            if !candidates.iter().any(|p| p.is_dir()) {
                bail!(
                    "Steam has not created a Proton prefix for {} yet. Launch the game once in Steam first.",
                    game.title
                );
            }
            let launcher = self
                .spawn_blocking(irori_runtime::protontricks::launch_command)
                .await?
                .with_context(|| {
                    format!(
                        "protontricks-launch is required to run mod tools in Steam Proton prefixes. Install protontricks or Flathub {}.",
                        irori_runtime::protontricks::FLATPAK_ID
                    )
                })?;
            let mut spec = irori_runtime::protontricks::launch_spec(
                launcher,
                &steam_dir,
                &id.app_name,
                exe_path,
                &tool.args,
            )
            .context("failed to build protontricks-launch command")?;
            if let Some(dir) = work_dir {
                spec.cwd = Some(dir.to_path_buf());
            }
            self.0
                .spawn_tracked_tool(id, spec, None, Some(Box::pin(after_exit)))?;
            return Ok(());
        }

        let target = Target {
            id,
            game,
            platform: InstallPlatform::Windows,
        };
        let mut argv = Vec::with_capacity(1 + tool.args.len());
        argv.push(exe_path.to_string_lossy().into_owned());
        argv.extend(tool.args.iter().cloned());
        let ctx = self.0.tool_op_context(id, CancellationToken::new());
        let mut prepared =
            irori_runtime::prepare_in_prefix(&app, &settings, target, argv, ctx).await?;
        if let Some(dir) = work_dir {
            prepared.command.cwd = Some(dir.to_path_buf());
        }
        self.0.spawn_tracked_tool(
            id,
            prepared.command,
            Some((prepared.wine, prepared.prefix)),
            Some(Box::pin(after_exit)),
        )?;
        Ok(())
    }

    /// Promote all generated files currently in `.written/` into a managed
    /// `<tool_name> Output` mod (replacing an existing output mod for the same
    /// tool in place).
    pub async fn promote_written_to_mod(
        &self,
        id: &GameId,
        tool_name: &str,
    ) -> Result<Option<(String, usize)>> {
        self.mod_game_idle(id)?;
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let app = self.settings.app();
        let tool_name = tool_name.to_string();
        let promoted = self
            .spawn_blocking(move || -> Result<Option<(String, usize)>> {
                let mut list = lib.load()?;
                lib.promote_written(&mut list, &tool_name, &app)
            })
            .await??;
        if promoted.is_some() {
            self.mods_changed(id);
        }
        Ok(promoted)
    }
}

struct ToolLaunchCtx<'a> {
    id: &'a GameId,
    game: &'a irori_core::GameInfo,
    game_dir: &'a Path,
    tool: &'a ModTool,
    exe_path: &'a Path,
    work_dir: Option<&'a Path>,
    applied: bool,
    written_before: usize,
}

fn resolve_tool_path(game_dir: &Path, raw: &str) -> PathBuf {
    let expanded = irori_core::paths::expand_home(raw.trim());
    if expanded.is_absolute() {
        expanded
    } else {
        game_dir.join(expanded)
    }
}

async fn missing_verbs_in_prefix(prefix: &Path, required: &[String]) -> Vec<String> {
    if required.is_empty() {
        return Vec::new();
    }
    let installed = irori_runtime::tools::read_winetricks_log(prefix).await;
    let mut missing = Vec::new();
    for verb in required {
        let lower = verb.to_ascii_lowercase();
        let in_log = installed.iter().any(|v| v.eq_ignore_ascii_case(&lower));
        if in_log || verb_detected_on_disk(prefix, &lower) {
            continue;
        }
        missing.push(verb.clone());
    }
    missing
}

/// Fallback filesystem check when a runtime was installed directly into the
/// prefix without writing `winetricks.log`.
fn verb_detected_on_disk(prefix: &Path, verb_lower: &str) -> bool {
    let drive_c = prefix.join("drive_c");
    match verb_lower {
        "dotnetdesktop8" => {
            let shared = drive_c.join("Program Files/dotnet/shared/Microsoft.WindowsDesktop.App");
            std::fs::read_dir(shared)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("8."))
        }
        "vcrun2022" => drive_c
            .join("windows/system32/vcruntime140_1.dll")
            .is_file(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn prefix_health_detects_missing_and_present_verbs_in_wine_and_proton_prefixes() {
        let tmp = tempfile::tempdir().unwrap();
        let pfx = tmp.path().join("compatdata/489830/pfx");
        std::fs::create_dir_all(pfx.join("drive_c/windows/system32")).unwrap();

        let required = vec!["dotnetdesktop8".to_string(), "vcrun2022".to_string()];
        assert_eq!(
            missing_verbs_in_prefix(&pfx, &required).await,
            vec!["dotnetdesktop8", "vcrun2022"]
        );

        // vcruntime140_1.dll on disk satisfies vcrun2022; winetricks.log satisfies dotnetdesktop8.
        std::fs::write(
            pfx.join("drive_c/windows/system32/vcruntime140_1.dll"),
            b"dll",
        )
        .unwrap();
        assert_eq!(
            missing_verbs_in_prefix(&pfx, &required).await,
            vec!["dotnetdesktop8"]
        );

        std::fs::write(pfx.join("winetricks.log"), "dotnetdesktop8\n").unwrap();
        assert!(missing_verbs_in_prefix(&pfx, &required).await.is_empty());
    }

    #[test]
    fn resolve_tool_path_anchors_relative_paths_to_game_dir() {
        let game_dir = Path::new("/games/SkyrimSE");
        assert_eq!(
            resolve_tool_path(game_dir, "Pandora/Pandora Behaviour Engine+.exe"),
            PathBuf::from("/games/SkyrimSE/Pandora/Pandora Behaviour Engine+.exe")
        );
        assert_eq!(
            resolve_tool_path(game_dir, "/opt/tools/xEdit.exe"),
            PathBuf::from("/opt/tools/xEdit.exe")
        );
    }
}
