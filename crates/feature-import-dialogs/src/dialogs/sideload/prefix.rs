//! Creating a Wine prefix ahead of launch (for portable Windows games without
//! an installer) and locating the game's executable inside it.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_core::cmd_spec::CancellationToken;
use irori_runtime::CreatedPrefix;
use irori_ui::backend;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::dialogs::{
    CapsuleBtnExt as _, ghost_btn, muted_xs, outline_btn, pick_file_in_dir, text,
};

use super::SideloadDialog;
use super::helpers::{danger_banner, hero_card, path_str, set_input};

pub(super) fn apply_saved_wine_setup(
    b: &irori_services::Backend,
    id: &irori_core::GameId,
    game: &irori_core::GameInfo,
    setup: &irori_ui::wine_choice::WineSetup,
    platform: irori_ui::store_ports::sideload::SideloadPlatform,
    is_prefix_tool: bool,
    preset_prefix: Option<&Path>,
) {
    setup.apply(b, id, game);
    if !is_prefix_tool || platform != irori_ui::store_ports::sideload::SideloadPlatform::Windows {
        return;
    }
    use irori_services_prefixes::PrefixServiceExt as _;
    let target_pfx = (!setup.prefix.trim().is_empty())
        .then(|| PathBuf::from(setup.prefix.trim()))
        .or_else(|| preset_prefix.map(PathBuf::from))
        .unwrap_or_else(|| {
            let gs = b.settings.game(id);
            irori_runtime::prefix_path(&b.settings.app(), &gs, game)
        });
    if let Err(e) = b.register_prefix_tool(&target_pfx, id, false) {
        tracing::warn!("registering prefix tool {id}: {e:#}");
    }
}

const MAX_SCAN_DEPTH: usize = 4;
const MAX_DIR_ENTRIES: usize = 2000;

#[derive(Debug, Clone, Default)]
pub(super) enum PrefixCreateState {
    #[default]
    Idle,
    Creating {
        cancel: CancellationToken,
    },
    Failed(SharedString),
}

impl PrefixCreateState {
    pub(super) fn is_busy(&self) -> bool {
        matches!(self, Self::Creating { .. })
    }

    pub(super) fn cancel(&self) {
        if let Self::Creating { cancel } = self {
            cancel.cancel();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PortableExeMatch {
    None,
    Found(PathBuf),
    Ambiguous(Vec<PathBuf>),
}

/// Scan `games_dir` for the main game `.exe`, ignoring installers/redistributables/tools.
pub(crate) async fn detect_portable_executable(games_dir: &Path, title: &str) -> PortableExeMatch {
    if !tokio::fs::metadata(games_dir)
        .await
        .is_ok_and(|m| m.is_dir())
    {
        return PortableExeMatch::None;
    }
    let raw = collect_portable_exes(games_dir).await;
    if raw.len() <= 1 {
        return raw
            .into_iter()
            .next()
            .map_or(PortableExeMatch::None, |(p, _)| PortableExeMatch::Found(p));
    }
    let wanted = squash(title);
    let mut scored = Vec::with_capacity(raw.len());
    for (path, depth) in raw {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = squash(&stem);
        let exact = !wanted.is_empty() && name == wanted;
        let partial = !wanted.is_empty()
            && !name.is_empty()
            && (wanted.contains(&name) || name.contains(&wanted));
        let is_tool = is_secondary_tool(&name, &wanted);
        let is_64 = path.to_string_lossy().to_ascii_lowercase().contains("64");
        let size_mb = tokio::fs::metadata(&path).await.map_or(0, |m| m.len()) / (1 << 20);
        scored.push((
            path,
            is_tool,
            exact,
            (
                !is_tool,
                exact,
                partial,
                std::cmp::Reverse(depth),
                is_64,
                size_mb,
            ),
        ));
    }
    irori_core::util::sort_by(&mut scored, |a, b| {
        b.3.cmp(&a.3).then_with(|| a.0.cmp(&b.0))
    });

    let primary_count = scored.iter().filter(|x| !x.1).count();
    let pool: Vec<_> = if primary_count > 0 {
        scored.into_iter().filter(|x| !x.1).collect()
    } else {
        scored
    };
    if primary_count == 1
        || (pool.first().is_some_and(|x| x.2) && !pool.get(1).is_some_and(|x| x.2))
    {
        return pool
            .into_iter()
            .next()
            .map_or(PortableExeMatch::None, |x| PortableExeMatch::Found(x.0));
    }
    PortableExeMatch::Ambiguous(pool.into_iter().map(|x| x.0).collect())
}

async fn collect_portable_exes(root: &Path) -> Vec<(PathBuf, usize)> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_SCAN_DEPTH {
            continue;
        }
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
            continue;
        };
        let mut seen = 0usize;
        while seen < MAX_DIR_ENTRIES {
            let Ok(Some(entry)) = entries.next_entry().await else {
                break;
            };
            seen += 1;
            let Ok(kind) = entry.file_type().await else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if kind.is_dir() && !is_ignored_dir(&lower) {
                stack.push((path, depth + 1));
            } else if kind.is_file() && lower.ends_with(".exe") && !is_ignored_exe(&lower) {
                out.push((path, depth));
            }
        }
    }
    out
}

fn is_ignored_exe(lower_name: &str) -> bool {
    const PARTS: &[&str] = &[
        "unins",
        "vcredist",
        "vc_redist",
        "dxsetup",
        "dxwebsetup",
        "setup",
        "install",
        "dotnet",
        "ndp4",
        "directx",
        "redist",
        "prereq",
        "physx",
        "oalinst",
        "crash",
        "bugreport",
        "errorreport",
        "updater",
        "patcher",
        "helper",
        "webhelper",
        "subprocess",
        "browsersubprocess",
        "qtwebengine",
        "cefprocess",
        "awesomium",
        "notification",
        "easyanticheat",
        "beservice",
        "battleye",
        "quicksfv",
    ];
    const WHOLE: &[&str] = &[
        "python", "pythonw", "java", "javaw", "7z", "unrar", "unzip", "dosbox", "scummvm", "wine",
        "sfv", "md5sum",
    ];
    let stem = lower_name
        .rsplit_once('.')
        .map_or(lower_name, |(s, _)| s)
        .trim_end_matches("64")
        .trim_end_matches("32")
        .trim_end_matches(['_', '-', ' ']);
    PARTS.iter().any(|p| lower_name.contains(p)) || WHOLE.contains(&stem)
}

fn is_ignored_dir(lower_name: &str) -> bool {
    const DIRS: &[&str] = &[
        "_commonredist",
        "commonredist",
        "redist",
        "redistributables",
        "__installer",
        "installer",
        "installers",
        "directx",
        "dotnet",
        "vcredist",
        "support",
        "prerequisites",
        "_redist",
        "easyanticheat",
        "battleye",
        "monobleedingedge",
        "jre",
        "jdk",
        "java",
        "python",
        "crashreporter",
        "crashpad",
        "thirdparty",
        "engine",
        "__macosx",
        "dosbox",
        "scummvm",
        "manual",
        "docs",
        "soundtrack",
        "ost",
        "extras",
        "mods",
        "saves",
        "screenshots",
    ];
    lower_name.starts_with('.') || DIRS.contains(&lower_name)
}

fn is_secondary_tool(stem: &str, title: &str) -> bool {
    const TOOLS: &[&str] = &[
        "launcher",
        "config",
        "settings",
        "editor",
        "server",
        "benchmark",
        "dedicated",
        "modmanager",
    ];
    TOOLS.iter().any(|t| stem.contains(t) && !title.contains(t))
}

fn squash(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn display_games_folder(created: &CreatedPrefix) -> String {
    created
        .games_dir
        .strip_prefix(&created.prefix)
        .map(|rel| rel.display().to_string())
        .unwrap_or_else(|_| created.games_dir.display().to_string())
}

impl SideloadDialog {
    pub(crate) fn apply_created_prefix(
        &mut self,
        created: CreatedPrefix,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(wine) = &self.wine {
            let shared = irori_runtime::shared_default_prefix(&backend(cx).settings.app());
            wine.update(cx, |w, cx| {
                w.set_default_prefix(&created.prefix, window, cx);
                if shared.as_deref() != Some(created.prefix.as_path()) {
                    w.set_prefix(&created.prefix, window, cx);
                }
            });
        }
        self.created_prefix = Some(created);
        (self.s.prefix_state, self.s.prefix_found_exe, self.error) =
            (PrefixCreateState::Idle, None, None);
        cx.notify();
    }

    pub(super) fn create_prefix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.s.prefix_state.is_busy() || self.installer.is_busy() || self.s.saving {
            return;
        }
        let title = text(&self.title, cx);
        if title.is_empty() {
            self.s.prefix_state =
                PrefixCreateState::Failed(t("library.sideload.prefix.error_title_first"));
            cx.notify();
            return;
        }
        let setup = self
            .wine
            .as_ref()
            .map(|w| w.read(cx).setup(cx))
            .unwrap_or_default();
        let cancel = CancellationToken::new();
        self.s.prefix_state = PrefixCreateState::Creating {
            cancel: cancel.clone(),
        };
        (self.s.prefix_found_exe, self.error) = (None, None);
        cx.notify();

        let (b, custom, c_task) = (
            backend(cx),
            (!setup.prefix.is_empty()).then_some(setup.prefix),
            cancel.clone(),
        );
        let task = irori_ui::run(cx, async move {
            b.create_wine_prefix(&title, setup.wine, custom.as_deref(), c_task)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                match result {
                    Ok(created) => this.apply_created_prefix(created, w, cx),
                    Err(e) => {
                        this.s.prefix_state = if irori_runtime::is_cancelled(&e) {
                            PrefixCreateState::Idle
                        } else {
                            PrefixCreateState::Failed(t_args(
                                "library.sideload.prefix.error_create",
                                &[("error", &format!("{e:#}"))],
                            ))
                        };
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn cancel_prefix_creation(&mut self, cx: &mut Context<Self>) {
        self.s.prefix_state.cancel();
        self.s.prefix_state = PrefixCreateState::Idle;
        cx.notify();
    }

    pub(super) fn open_created_prefix_folder(&self, cx: &mut App) {
        if let Some(created) = &self.created_prefix {
            cx.open_with_system(&created.games_dir);
        }
    }

    pub(super) fn find_executable_in_created_prefix(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (false, Some(created)) = (self.s.finding_prefix_exe, self.created_prefix.clone())
        else {
            return;
        };
        let (title, games_dir) = (text(&self.title, cx), created.games_dir.clone());
        (self.s.finding_prefix_exe, self.s.prefix_found_exe) = (true, None);
        cx.notify();

        let task = irori_ui::run(cx, async move {
            Ok(detect_portable_executable(&games_dir, &title).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await.unwrap_or(PortableExeMatch::None);
            let _ = this.update_in(cx, |this, w, cx| {
                this.s.finding_prefix_exe = false;
                match outcome {
                    PortableExeMatch::Found(exe) => {
                        let val = path_str(&exe);
                        let name = exe
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| val.clone());
                        set_input(&this.executable, val, w, cx);
                        (this.s.prefix_found_exe, this.error) = (Some(name.into()), None);
                        cx.notify();
                    }
                    PortableExeMatch::None | PortableExeMatch::Ambiguous(_) => {
                        cx.notify();
                        let picked = pick_file_in_dir(
                            created.games_dir.clone(),
                            t("library.sideload.picker.select"),
                            cx,
                        );
                        this.finish_browse(|d| &d.executable, picked, w, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn render_prefix_tools(
        &self,
        no_builds: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let content = if let Some(created) = &self.created_prefix {
            let (folder, finding) = (display_games_folder(created), self.s.finding_prefix_exe);
            let open_btn = outline_btn(
                "sideload-prefix-open-folder",
                t("library.sideload.prefix.open_folder"),
                cx.listener(|t, _, _, cx| t.open_created_prefix_folder(cx)),
            )
            .with_icon(IconName::FolderOpen)
            .with_debug("sideload-prefix-open-folder");
            let find_lbl = if finding {
                t("library.sideload.prefix.finding_executable")
            } else {
                t("library.sideload.prefix.find_executable")
            };
            let find_btn = outline_btn(
                "sideload-prefix-find-exe",
                find_lbl,
                cx.listener(|t, _, w, cx| t.find_executable_in_created_prefix(w, cx)),
            )
            .with_icon(IconName::Search)
            .with_loading(finding)
            .with_disabled(finding)
            .with_debug("sideload-prefix-find-exe");
            let mut card = hero_card(
                "sideload-prefix-ready",
                IconName::Check,
                PillTone::Success,
                t("library.sideload.prefix.ready_title"),
                t_args("library.sideload.prefix.ready_body", &[("folder", &folder)]),
            );
            card.actions = vec![open_btn.into_any_element(), find_btn.into_any_element()];
            card.footer = self.s.prefix_found_exe.clone().map(|exe| {
                div()
                    .id("sideload-prefix-found-exe")
                    .debug_selector(|| "sideload-prefix-found-exe".into())
                    .px_4()
                    .py_2()
                    .text_xs()
                    .font_medium()
                    .text_color(c.success_fg)
                    .child(t_args(
                        "library.sideload.prefix.found_executable",
                        &[("program", exe.as_ref())],
                    ))
                    .into_any_element()
            });
            card.into_any_element()
        } else if self.s.prefix_state.is_busy() {
            h_flex()
                .id("sideload-prefix-creating")
                .debug_selector(|| "sideload-prefix-creating".into())
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(Spinner::new().small())
                        .child(muted_xs(t("library.sideload.prefix.creating"), cx).truncate()),
                )
                .child(ghost_btn(
                    "sideload-prefix-cancel",
                    t("library.common.cancel"),
                    cx.listener(|t, _, _, cx| t.cancel_prefix_creation(cx)),
                ))
                .into_any_element()
        } else {
            let err = match &self.s.prefix_state {
                PrefixCreateState::Failed(msg) => Some(msg.clone()),
                _ => None,
            };
            let create = outline_btn(
                "sideload-create-prefix",
                t("library.sideload.prefix.create"),
                cx.listener(|t, _, w, cx| t.create_prefix(w, cx)),
            )
            .with_icon(IconName::FolderPlus)
            .with_disabled(no_builds || self.installer.is_busy() || self.s.saving)
            .with_debug("sideload-create-prefix");
            v_flex()
                .w_full()
                .gap_2()
                .when_some(err, |col, msg| {
                    col.child(
                        div()
                            .debug_selector(|| "sideload-prefix-error".into())
                            .w_full()
                            .child(danger_banner("sideload-prefix-error", msg, cx)),
                    )
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap_2()
                        .child(muted_xs(t("library.sideload.prefix.hint"), cx).flex_1())
                        .child(create),
                )
                .into_any_element()
        };
        div()
            .w_full()
            .pt_2p5()
            .border_t_1()
            .border_color(c.hairline)
            .child(content)
            .into_any_element()
    }
}
