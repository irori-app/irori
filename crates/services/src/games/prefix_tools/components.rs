//! An immutable, reviewed plan. Resolve the destination again before each write.
use super::*;
use irori_core::Runner;
use irori_runtime::{VerbOutcome, protontricks, tools};

#[derive(Clone)]
pub struct ComponentPlan {
    pub prefix: PathBuf,
    pub verbs: Vec<String>,
    pub profile: Option<String>,
    /// Settings record history, not current state, even without "=" (e.g. win10).
    pub settings: Vec<String>,
}

impl ComponentPlan {
    fn already_applied(&self, verb: &str, log: &[String]) -> bool {
        !verb.contains('=')
            && !self
                .settings
                .iter()
                .any(|key| key.eq_ignore_ascii_case(verb))
            && log.iter().any(|entry| entry.eq_ignore_ascii_case(verb))
    }
}

#[derive(Debug)]
pub struct SnapshotFailure;
impl std::fmt::Display for SnapshotFailure {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.write_str("Could not back up the prefix")
    }
}
impl std::error::Error for SnapshotFailure {}

fn validate_plan(items: &[String]) -> Result<()> {
    anyhow::ensure!(!items.is_empty(), "Empty component list");
    let mut seen = std::collections::HashSet::new();
    for item in items {
        tools::validate_winetricks_arg(item)?;
        let name = item
            .split('=')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        anyhow::ensure!(seen.insert(name), "Conflicting components: {item}");
    }
    Ok(())
}

pub trait PrefixComponents {
    fn component_prefix(&self, id: &GameId) -> Result<PathBuf>;
    fn install_components(
        &self,
        id: &GameId,
        plan: &ComponentPlan,
        skip_snapshot_once: bool,
    ) -> impl Future<Output = Result<Vec<VerbOutcome>>> + Send;
    fn run_proton_program(
        &self,
        id: &GameId,
        program: &Path,
    ) -> impl Future<Output = Result<()>> + Send;
}

impl PrefixComponents for Backend {
    /// Call on a worker. Canonical paths also key the prefix operation lock.
    fn component_prefix(&self, id: &GameId) -> Result<PathBuf> {
        let app = self.settings.app();
        let game = self.game(id).context("Unknown game")?;
        if id.runner == Runner::Steam {
            anyhow::ensure!(
                cfg!(target_os = "linux") && !(app.steam_use_aurelia && app.steam_aurelia_launch),
                "Steam must manage this Proton prefix"
            );
            let steam = irori_runtime::locations::steam_path(&app);
            let prefix =
                protontricks::resolve_prefix(game.install_path().as_deref(), &steam, &id.app_name)?
                    .context("Start the game once with Proton in Steam first.")?;
            anyhow::ensure!(
                prefix.join("system.reg").try_exists()?,
                "Steam has not initialized the Proton prefix yet."
            );
            return Ok(prefix);
        }
        let path = irori_runtime::prefix_path(&app, &self.settings.game(id), &game);
        Ok(if path.try_exists()? {
            path.canonicalize()?
        } else {
            path
        })
    }

    async fn install_components(
        &self,
        id: &GameId,
        plan: &ComponentPlan,
        skip_snapshot_once: bool,
    ) -> Result<Vec<VerbOutcome>> {
        validate_plan(&plan.verbs)?;
        let prefix = &plan.prefix;
        let _lock = self
            .prefix_lock(prefix)
            .try_lock_owned()
            .context("Prefix in use")?;
        anyhow::ensure!(!self.statuses.is_busy(id), "Game in use");
        self.verify_component_target(id, prefix)?;
        let app = self.settings.app();
        let game = self.game(id).context("Unknown game")?;
        let settings = self.settings.game(id);
        let steam = id.runner == Runner::Steam;
        let steam_dir = irori_runtime::locations::steam_path(&app);
        anyhow::ensure!(
            !steam || protontricks::command().is_some(),
            "Install Protontricks first."
        );
        let _status = self.statuses.guard(id, StatusKind::Winetricks);
        let mut installed = tools::checked_winetricks_log(prefix).await?;
        let mut outcomes = Vec::new();
        let mut started = false;
        for (i, verb) in plan.verbs.iter().enumerate() {
            if plan.already_applied(verb, &installed) {
                outcomes.push(VerbOutcome {
                    verb: verb.clone(),
                    installed: false,
                    skipped: true,
                    error: None,
                });
                continue;
            }
            if !started && !skip_snapshot_once {
                self.before_prefix_tool_hook(
                    prefix,
                    if steam { "protontricks" } else { "winetricks" },
                )
                .await
                .context(SnapshotFailure)?;
                self.verify_component_target(id, prefix)?;
            }
            started = true;
            let ctx = self.op_context(id, CancellationToken::new());
            (ctx.step)(&format!("{} / {} · {verb}", i + 1, plan.verbs.len()));
            let result = async {
                anyhow::ensure!(self.component_prefix(id)? == *prefix, "Prefix changed");
                if steam {
                    anyhow::ensure!(
                        irori_runtime::locations::steam_path(&self.settings.app()) == steam_dir,
                        "Steam installation changed"
                    );
                    protontricks::run(&steam_dir, &id.app_name, std::slice::from_ref(verb), &ctx)
                        .await?
                        .check()
                } else {
                    let target = Target {
                        id,
                        game: &game,
                        platform: InstallPlatform::Windows,
                    };
                    Box::pin(irori_runtime::winetricks(
                        &app,
                        &settings,
                        target,
                        vec![verb.clone()],
                        ctx,
                    ))
                    .await?
                    .check()
                }
            }
            .await;
            if result.is_ok() {
                installed.push(verb.clone());
            }
            outcomes.push(VerbOutcome {
                verb: verb.clone(),
                installed: result.is_ok(),
                skipped: false,
                error: result.err().map(|e| format!("{e:#}")),
            });
        }
        if let Some(profile) = &plan.profile
            && self.component_prefix(id)? == *prefix
        {
            let marker = tools::build_marker(profile, installed);
            tools::write_prefix_profile_marker_async(prefix, marker).await?;
        }
        Ok(outcomes)
    }

    async fn run_proton_program(&self, id: &GameId, program: &Path) -> Result<()> {
        anyhow::ensure!(id.runner == Runner::Steam, "Expected Steam game");
        let prefix = self.component_prefix(id)?;
        let _lock = self
            .prefix_lock(&prefix)
            .try_lock_owned()
            .context("Prefix in use")?;
        self.verify_component_target(id, &prefix)?;
        let steam = irori_runtime::locations::steam_path(&self.settings.app());
        let launcher =
            protontricks::launch_command().context("Install protontricks-launch first")?;
        let spec = protontricks::launch_spec(launcher, &steam, &id.app_name, program, &[])
            .context("Invalid executable")?;
        process::run(&spec, process::RunOptions::default())
            .await?
            .check()?;
        Ok(())
    }
}

impl Backend {
    pub(super) fn verify_component_target(&self, id: &GameId, prefix: &Path) -> Result<()> {
        anyhow::ensure!(
            self.component_prefix(id)? == prefix,
            "Prefix changed. Review the destination again."
        );
        anyhow::ensure!(
            !self.is_running(id)
                && self.running_game_in_prefix(id, prefix).is_none()
                && !irori_runtime::prefix::is_prefix_active(prefix),
            "Close the game and other prefix tools first."
        );
        if prefix.try_exists()? {
            anyhow::ensure!(
                prefix.is_dir() && !prefix.metadata()?.permissions().readonly(),
                "Prefix is not writable"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn winetricks_history_only_skips_packages() {
        let plan = ComponentPlan {
            prefix: PathBuf::new(),
            verbs: vec!["corefonts".into(), "win10".into(), "graphics=x11".into()],
            profile: None,
            settings: vec!["win10".into()],
        };
        assert!(plan.already_applied("CoreFonts", &plan.verbs));
        assert!(!plan.already_applied("win10", &plan.verbs));
        assert!(!plan.already_applied("graphics=x11", &plan.verbs));
        assert!(!plan.already_applied("vcrun2022", &plan.verbs));
    }

    #[test]
    fn winetricks_plan_rejects_conflicts_and_flags() {
        assert!(validate_plan(&["vcrun2022".into(), "renderer=gdi".into()]).is_ok());
        assert!(validate_plan(&["renderer=gdi".into(), "renderer=vulkan".into()]).is_err());
        assert!(validate_plan(&["--force".into()]).is_err());
        assert!(validate_plan(&[]).is_err());
    }
}
