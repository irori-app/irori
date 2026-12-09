//! Creating a Wine prefix ahead of launch (for portable Windows games without
//! an installer) and locating the game's executable inside it.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
use irori_core::process::CancellationToken;
use irori_runtime::CreatedPrefix;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};

use crate::dialogs::{pick_file_in_dir, text};

use super::SideloadDialog;

/// How deep inside `<drive_c>/Games/<sanitized_title>` to search for `.exe`s.
const MAX_SCAN_DEPTH: usize = 4;
/// Upper bound on directory entries read per folder during executable scan.
const MAX_DIR_ENTRIES: usize = 2000;

/// Progress of creating a Wine prefix for a portable game before saving.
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

/// Outcome of scanning a portable game's prefix folder for its main `.exe`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PortableExeMatch {
    /// No game executable was found.
    None,
    /// One clear primary game executable was identified.
    Found(PathBuf),
    /// Multiple plausible game executables were found; ask the user to pick.
    Ambiguous(Vec<PathBuf>),
}

/// Scan `games_dir` (`<drive_c>/Games/<sanitized_title>`) for the main game
/// `.exe`, ignoring installers, uninstallers, redistributables, and crash
/// handlers. Reads the filesystem; call off the UI thread.
pub(crate) fn detect_portable_executable(games_dir: &Path, title: &str) -> PortableExeMatch {
    if !games_dir.is_dir() {
        return PortableExeMatch::None;
    }
    let mut raw = Vec::new();
    collect_portable_exes(games_dir, 0, &mut raw);
    if raw.is_empty() {
        return PortableExeMatch::None;
    }
    if raw.len() == 1 {
        return raw
            .into_iter()
            .next()
            .map_or(PortableExeMatch::None, |(path, _)| {
                PortableExeMatch::Found(path)
            });
    }

    let wanted = squash(title);
    let mut scored: Vec<_> = raw
        .into_iter()
        .map(|(path, depth)| {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = squash(&stem);
            let exact_title = !wanted.is_empty() && name == wanted;
            let partial_title = !wanted.is_empty()
                && !name.is_empty()
                && (wanted.contains(&name) || name.contains(&wanted));
            let is_tool = is_secondary_tool(&name, &wanted);
            let is_64 = path.to_string_lossy().to_ascii_lowercase().contains("64");
            let size_mb = std::fs::metadata(&path).map_or(0, |m| m.len()) / (1 << 20);
            (
                path,
                is_tool,
                exact_title,
                (
                    !is_tool,
                    exact_title,
                    partial_title,
                    std::cmp::Reverse(depth),
                    is_64,
                    size_mb,
                ),
            )
        })
        .collect();

    irori_core::util::sort_by(&mut scored, |a, b| {
        b.3.cmp(&a.3).then_with(|| a.0.cmp(&b.0))
    });

    let primary_count = scored.iter().filter(|(_, is_tool, _, _)| !*is_tool).count();
    if primary_count == 1 {
        if let Some((path, _, _, _)) = scored.into_iter().find(|(_, is_tool, _, _)| !*is_tool) {
            return PortableExeMatch::Found(path);
        }
        return PortableExeMatch::None;
    }

    let pool: Vec<_> = if primary_count > 1 {
        scored
            .into_iter()
            .filter(|(_, is_tool, _, _)| !*is_tool)
            .collect()
    } else {
        scored
    };

    let top_exact = pool.first().is_some_and(|(_, _, exact, _)| *exact);
    let second_exact = pool.get(1).is_some_and(|(_, _, exact, _)| *exact);
    if top_exact && !second_exact {
        if let Some((path, _, _, _)) = pool.into_iter().next() {
            return PortableExeMatch::Found(path);
        }
        return PortableExeMatch::None;
    }

    PortableExeMatch::Ambiguous(pool.into_iter().map(|(path, _, _, _)| path).collect())
}

fn collect_portable_exes(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, usize)>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(MAX_DIR_ENTRIES) {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if kind.is_dir() {
            if !is_ignored_dir(&lower) {
                collect_portable_exes(&path, depth + 1, out);
            }
        } else if kind.is_file() && lower.ends_with(".exe") && !is_ignored_exe(&lower) {
            out.push((path, depth));
        }
    }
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

fn is_secondary_tool(squashed_stem: &str, squashed_title: &str) -> bool {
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
    TOOLS
        .iter()
        .any(|t| squashed_stem.contains(t) && !squashed_title.contains(t))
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
    /// Freeze the created prefix on the dialog and pin it in `WineChoice` so
    /// subsequent title edits never silently switch to a different prefix.
    pub(crate) fn apply_created_prefix(
        &mut self,
        created: CreatedPrefix,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(wine) = &self.wine {
            wine.update(cx, |w, cx| {
                w.set_default_prefix(&created.prefix, window, cx);
                w.set_prefix(&created.prefix, window, cx);
            });
        }
        self.created_prefix = Some(created);
        self.prefix_state = PrefixCreateState::Idle;
        self.prefix_found_exe = None;
        self.error = None;
        cx.notify();
    }

    pub(super) fn create_prefix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefix_state.is_busy() || self.installer.is_busy() || self.saving {
            return;
        }
        let title = text(&self.title, cx);
        if title.is_empty() {
            self.prefix_state =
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
        self.prefix_state = PrefixCreateState::Creating {
            cancel: cancel.clone(),
        };
        self.prefix_found_exe = None;
        self.error = None;
        cx.notify();

        let b = backend(cx);
        let custom_prefix = (!setup.prefix.is_empty()).then_some(setup.prefix);
        let cancel_for_task = cancel.clone();
        let task = irori_ui::run(cx, async move {
            b.create_wine_prefix(
                &title,
                setup.wine,
                custom_prefix.as_deref(),
                cancel_for_task,
            )
            .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                match result {
                    Ok(created) => this.apply_created_prefix(created, window, cx),
                    Err(e) => {
                        if irori_runtime::is_cancelled(&e) {
                            this.prefix_state = PrefixCreateState::Idle;
                        } else {
                            this.prefix_state = PrefixCreateState::Failed(t_args(
                                "library.sideload.prefix.error_create",
                                &[("error", &format!("{e:#}"))],
                            ));
                        }
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn cancel_prefix_creation(&mut self, cx: &mut Context<Self>) {
        self.prefix_state.cancel();
        self.prefix_state = PrefixCreateState::Idle;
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
        if self.finding_prefix_exe {
            return;
        }
        let Some(created) = self.created_prefix.clone() else {
            return;
        };
        let title = text(&self.title, cx);
        self.finding_prefix_exe = true;
        self.prefix_found_exe = None;
        cx.notify();

        let games_dir = created.games_dir.clone();
        let scan =
            backend(cx).spawn_blocking(move || detect_portable_executable(&games_dir, &title));
        let task = irori_ui::run(cx, async move { Ok(scan.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await.unwrap_or(PortableExeMatch::None);
            this.update_in(cx, |this, window, cx| {
                this.finding_prefix_exe = false;
                match outcome {
                    PortableExeMatch::Found(exe) => {
                        let value = exe.to_string_lossy().into_owned();
                        let name = exe
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| value.clone());
                        this.executable
                            .update(cx, |s, cx| s.set_value(value, window, cx));
                        this.prefix_found_exe = Some(name.into());
                        this.error = None;
                        cx.notify();
                    }
                    PortableExeMatch::None | PortableExeMatch::Ambiguous(_) => {
                        cx.notify();
                        let picked = pick_file_in_dir(
                            created.games_dir.clone(),
                            t("library.sideload.picker.select"),
                            cx,
                        );
                        this.finish_browse(|d| &d.executable, picked, window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Prefix creation and post-creation follow-up actions shown inside the
    /// Compatibility -> Prefix section when adding a Windows/Wine game.
    pub(super) fn render_prefix_tools(
        &self,
        no_builds: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let ready_fg = legible(theme.success, &[theme.background], TEXT_CONTRAST, cx);

        let content = if let Some(created) = &self.created_prefix {
            let folder = display_games_folder(created);
            let finding = self.finding_prefix_exe;
            let found_exe = self.prefix_found_exe.clone();
            v_flex()
                .id("sideload-prefix-ready")
                .debug_selector(|| "sideload-prefix-ready".into())
                .w_full()
                .gap_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_semibold()
                        .text_color(ready_fg)
                        .child(Icon::new(IconName::Check).xsmall().flex_shrink_0())
                        .child(t("library.sideload.prefix.ready_title")),
                )
                .child(div().text_xs().text_color(muted).child(t_args(
                    "library.sideload.prefix.ready_body",
                    &[("folder", &folder)],
                )))
                .when_some(found_exe, |col, exe| {
                    col.child(
                        div()
                            .id("sideload-prefix-found-exe")
                            .debug_selector(|| "sideload-prefix-found-exe".into())
                            .text_xs()
                            .font_medium()
                            .text_color(ready_fg)
                            .child(t_args(
                                "library.sideload.prefix.found_executable",
                                &[("program", exe.as_ref())],
                            )),
                    )
                })
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            Button::new("sideload-prefix-open-folder")
                                .debug_selector(|| "sideload-prefix-open-folder".into())
                                .small()
                                .outline()
                                .rounded_full()
                                .icon(IconName::FolderOpen)
                                .label(t("library.sideload.prefix.open_folder"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_created_prefix_folder(cx);
                                })),
                        )
                        .child(
                            Button::new("sideload-prefix-find-exe")
                                .debug_selector(|| "sideload-prefix-find-exe".into())
                                .small()
                                .outline()
                                .rounded_full()
                                .icon(IconName::Search)
                                .label(if finding {
                                    t("library.sideload.prefix.finding_executable")
                                } else {
                                    t("library.sideload.prefix.find_executable")
                                })
                                .loading(finding)
                                .disabled(finding)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.find_executable_in_created_prefix(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        } else if self.prefix_state.is_busy() {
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
                        .text_xs()
                        .text_color(muted)
                        .child(Spinner::new().small())
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(t("library.sideload.prefix.creating")),
                        ),
                )
                .child(
                    Button::new("sideload-prefix-cancel")
                        .small()
                        .ghost()
                        .rounded_full()
                        .label(t("library.common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_prefix_creation(cx);
                        })),
                )
                .into_any_element()
        } else {
            let err = match &self.prefix_state {
                PrefixCreateState::Failed(msg) => Some(msg.clone()),
                PrefixCreateState::Idle | PrefixCreateState::Creating { .. } => None,
            };
            let disabled = no_builds || self.installer.is_busy() || self.saving;
            v_flex()
                .w_full()
                .gap_2()
                .when_some(err, |col, msg| {
                    col.child(
                        div()
                            .debug_selector(|| "sideload-prefix-error".into())
                            .w_full()
                            .child(Alert::error("sideload-prefix-error", msg)),
                    )
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(muted)
                                .child(t("library.sideload.prefix.hint")),
                        )
                        .child(
                            Button::new("sideload-create-prefix")
                                .debug_selector(|| "sideload-create-prefix".into())
                                .small()
                                .outline()
                                .rounded_full()
                                .icon(IconName::FolderPlus)
                                .label(t("library.sideload.prefix.create"))
                                .disabled(disabled)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_prefix(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        };

        div()
            .w_full()
            .pt_2p5()
            .border_t_1()
            .border_color(hairline)
            .child(content)
            .into_any_element()
    }
}
