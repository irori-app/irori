//! A Windows file opened with Irori from the file manager (a double-clicked
//! `.exe`, `.msi`, `.bat`, `.cmd` or `.reg`), or a link of another program's
//! scheme pointed at Irori (`ddnet:…`): ask which Wine prefix opens it, then
//! open it there.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, rems,
};
use irori_services::prefixes::PrefixEntry;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;

use crate::ops::{notify_error, notify_success};

/// Ask which Wine prefix opens `file`, then open it there.
pub fn open_windows_file_dialog(file: PathBuf, window: &mut Window, cx: &mut gpui_kit::App) {
    open_picker(Opened::File(file), window, cx);
}

/// Ask which Wine prefix opens the link `uri` (a scheme another program
/// registered there), then open it there.
pub fn open_windows_uri_dialog(uri: String, window: &mut Window, cx: &mut gpui_kit::App) {
    open_picker(Opened::Uri(uri), window, cx);
}

fn open_picker(opened: Opened, window: &mut Window, cx: &mut gpui_kit::App) {
    let title = match &opened {
        Opened::File(_) => t("game.windows_file.title"),
        Opened::Uri(_) => t("game.windows_file.uri_title"),
    };
    let picker = cx.new(|cx| WindowsFilePicker::new(opened, window, cx));
    window.open_dialog(cx, move |d, window, _| {
        let rem = window.rem_size();
        let max_w = (visible_size(window).width - rem * 4.).max(rem * 20.);
        d.title(title.clone())
            .w((rem * 32.).min(max_w))
            .child(picker.clone())
    });
}

/// What the picker opens in the chosen Wine prefix.
#[derive(Clone)]
enum Opened {
    File(PathBuf),
    Uri(String),
}

impl Opened {
    /// How the picker and its notices name it: a file by its name, a link
    /// as it is (the user should see what a page or program handed over),
    /// shortened past [`LINK_SHOWN_CHARS`].
    fn name(&self) -> String {
        match self {
            Opened::File(file) => file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| file.display().to_string()),
            Opened::Uri(uri) => shown_link(uri),
        }
    }
}

/// Characters of a link the picker shows; links may run to thousands.
const LINK_SHOWN_CHARS: usize = 160;

fn shown_link(uri: &str) -> String {
    match uri.char_indices().nth(LINK_SHOWN_CHARS) {
        Some((end, _)) => format!("{}…", uri.get(..end).unwrap_or(uri)),
        None => uri.to_string(),
    }
}

struct WindowsFilePicker {
    opened: Opened,
    /// Wine prefixes Irori knows about, recently played games first.
    prefixes: Vec<PrefixEntry>,
    /// Indices into `prefixes` that match the search.
    shown: Vec<usize>,
    chosen: Option<PathBuf>,
    query: Entity<InputState>,
    home: Option<PathBuf>,
    loading: bool,
    starting: bool,
    load_gen: u64,
    _subscriptions: Vec<Subscription>,
}

impl WindowsFilePicker {
    fn new(opened: Opened, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("game.windows_file.search")));
        let models = irori_ui::models(cx).clone();
        let subscriptions = vec![
            cx.subscribe_in(
                &query,
                window,
                |this: &mut Self, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.filter(cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.open(window, cx),
                    _ => {}
                },
            ),
            cx.observe_in(&models.library, window, |this, _, window, cx| {
                this.reload(window, cx);
            }),
            cx.observe_in(&models.settings, window, |this, _, window, cx| {
                this.reload(window, cx);
            }),
        ];
        let mut picker = Self {
            opened,
            prefixes: Vec::new(),
            shown: Vec::new(),
            chosen: None,
            query,
            home: Some(irori_runtime::locations::home()).filter(|p| p != Path::new("/")),
            loading: true,
            starting: false,
            load_gen: 0,
            _subscriptions: subscriptions,
        };
        picker.reload(window, cx);
        picker
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_gen = self.load_gen.wrapping_add(1);
        let generation = self.load_gen;
        if self.prefixes.is_empty() {
            self.loading = true;
            cx.notify();
        }
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let recent = b.userdata.snapshot().recent.clone();
            let mut list = b.windows_file_prefixes().await;
            sort_prefixes(&mut list, &recent);
            list
        });
        cx.spawn_in(window, async move |this, cx| {
            let list = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this.load_gen != generation {
                    return;
                }
                this.loading = false;
                this.prefixes = list;
                this.filter(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let needle = self.query.read(cx).value().trim().to_lowercase();
        self.shown = filter_prefix_indices(&self.prefixes, &needle);
        // Keep the choice visible: a hidden prefix would open unseen.
        let visible = |path: &PathBuf| {
            self.shown
                .iter()
                .filter_map(|&ix| self.prefixes.get(ix))
                .any(|p| p.path == *path)
        };
        if !self.chosen.as_ref().is_some_and(visible) {
            self.chosen = self
                .shown
                .first()
                .and_then(|&ix| self.prefixes.get(ix))
                .map(|p| p.path.clone());
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.chosen.clone().filter(|_| !self.starting) else {
            return;
        };
        let label = self
            .prefixes
            .iter()
            .find(|p| p.path == path)
            .map(primary_label)
            .unwrap_or_else(|| path.display().to_string());
        self.starting = true;
        cx.notify();
        let b = backend(cx);
        let opened = self.opened.clone();
        let task = irori_ui::run(cx, async move {
            match &opened {
                Opened::File(file) => b.open_windows_file_in_prefix(&path, file).await,
                Opened::Uri(uri) => b.open_windows_uri_in_prefix(&path, uri).await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.starting = false;
                let name = this.opened.name();
                let is_uri = matches!(this.opened, Opened::Uri(_));
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        let message = if is_uri {
                            t_args(
                                "game.windows_file.uri_started",
                                &[("link", &name), ("prefix", &label)],
                            )
                        } else {
                            t_args(
                                "game.windows_file.started",
                                &[("file", &name), ("prefix", &label)],
                            )
                        };
                        notify_success(window, cx, message);
                    }
                    Err(e) => {
                        let heading = if is_uri {
                            t_args("game.windows_file.uri_failed", &[("link", &name)])
                        } else {
                            t_args("game.ops.run_failed", &[("path", &name)])
                        };
                        notify_error(window, cx, heading, &e)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Height of one prefix row in the picker, in rems (title + muted subtitle).
const PREFIX_ROW_REMS: f32 = 3.25;

impl Render for WindowsFilePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let starting = self.starting;
        let stores_ready = backend(cx).stores_ready();
        let waiting = (self.loading || !stores_ready) && self.prefixes.is_empty();
        let row_h = window.rem_size() * PREFIX_ROW_REMS;
        let count = self.shown.len();
        let sizes = std::rc::Rc::new(vec![gpui_kit::size(gpui_kit::px(0.), row_h); count]);
        let list = gpui_kit::component::v_virtual_list(
            cx.entity(),
            "windows-file-prefixes",
            sizes,
            move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|row| {
                        let ix = *this.shown.get(row)?;
                        let entry = this.prefixes.get(ix)?;
                        let path = entry.path.clone();
                        let checked = this.chosen.as_ref() == Some(&path);
                        let primary: SharedString = primary_label(entry).into();
                        let subtitle = subtitle_label(entry, this.home.as_deref());
                        Some(
                            div()
                                .h(rems(PREFIX_ROW_REMS))
                                .flex()
                                .items_center()
                                .min_w_0()
                                .child(
                                    Radio::new(("windows-file-prefix", ix))
                                        .w_full()
                                        .accessibility_label(primary.clone())
                                        .checked(checked)
                                        .disabled(starting)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.chosen = Some(path.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            v_flex()
                                                .w_full()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(primary),
                                                )
                                                .when_some(subtitle, |col, sub| {
                                                    col.child(
                                                        div()
                                                            .w_full()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .child(sub),
                                                    )
                                                }),
                                        ),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect()
            },
        )
        .w_full()
        .h(rems(PREFIX_ROW_REMS * count.clamp(1, 6) as f32));
        let is_uri = matches!(self.opened, Opened::Uri(_));
        let body = if waiting {
            h_flex()
                .py_3()
                .gap_2()
                .items_center()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(t("game.windows_file.loading"))
                .into_any_element()
        } else if self.prefixes.is_empty() {
            div()
                .text_sm()
                .child(if is_uri {
                    t("game.windows_file.uri_no_games")
                } else {
                    t("game.windows_file.no_games")
                })
                .into_any_element()
        } else if self.shown.is_empty() {
            div()
                .h(rems(PREFIX_ROW_REMS))
                .text_sm()
                .text_color(muted)
                .child(t("game.windows_file.no_matches"))
                .into_any_element()
        } else {
            list.into_any_element()
        };
        v_flex()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .text_color(muted)
                    .child(match &self.opened {
                        Opened::File(_) => {
                            t_args("game.windows_file.body", &[("file", &self.opened.name())])
                        }
                        Opened::Uri(_) => t_args(
                            "game.windows_file.uri_body",
                            &[("link", &self.opened.name())],
                        ),
                    }),
            )
            .when(!self.prefixes.is_empty(), |col| {
                col.child(Input::new(&self.query).prefix(Icon::new(IconName::Search).small()))
            })
            .child(body)
            .when(!stores_ready && !self.prefixes.is_empty(), |col| {
                col.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .text_color(muted)
                        .child(Spinner::new().small())
                        .child(t("game.windows_file.loading")),
                )
            })
            .child(
                h_flex().justify_end().child(
                    Button::new("windows-file-open")
                        .primary()
                        .icon(IconName::Play)
                        .label(t("game.windows_file.open"))
                        .loading(starting)
                        .disabled(starting || self.chosen.is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.open(window, cx))),
                ),
            )
    }
}

/// Primary label for one prefix row: the installed game titles when games own
/// the prefix directly, else the prefix folder name (for launchers, the global
/// default, former-game prefixes, and standalone folders).
fn primary_label(entry: &PrefixEntry) -> String {
    if !entry.games.is_empty() && !entry.is_launcher && !entry.is_default {
        entry
            .games
            .iter()
            .map(|(_, title)| title.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        entry.name()
    }
}

/// Secondary muted line for one prefix row.
fn subtitle_label(entry: &PrefixEntry, home: Option<&Path>) -> Option<SharedString> {
    if !entry.games.is_empty() && (entry.is_launcher || entry.is_default) {
        Some(
            entry
                .games
                .iter()
                .map(|(_, title)| title.as_str())
                .collect::<Vec<_>>()
                .join(", ")
                .into(),
        )
    } else if !entry.games.is_empty() {
        Some(shorten_home(&entry.path, home).into())
    } else if !entry.former.is_empty() {
        Some(t_args(
            "game.windows_file.former",
            &[("games", &entry.former.join(", "))],
        ))
    } else if entry.is_launcher {
        Some(t("game.windows_file.launcher_prefix"))
    } else if entry.is_default {
        Some(t("game.windows_file.default_prefix"))
    } else {
        Some(shorten_home(&entry.path, home).into())
    }
}

fn shorten_home(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(rest) = path.strip_prefix(home)
    {
        if rest.as_os_str().is_empty() {
            return "~".into();
        }
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

/// Sort prefixes with recently played games first, then installed-game
/// prefixes, then launcher/default/former prefixes, then standalone folders.
fn sort_prefixes(list: &mut [PrefixEntry], recent: &[String]) {
    irori_core::util::sort_by_cached_key(list, |entry| {
        let recent_rank = entry
            .games
            .iter()
            .filter_map(|(id, _)| {
                let key = id.key();
                recent.iter().position(|k| *k == key)
            })
            .min()
            .unwrap_or(usize::MAX);
        let category = if !entry.games.is_empty() {
            0u8
        } else if entry.is_launcher || entry.is_default || !entry.former.is_empty() {
            1
        } else {
            2
        };
        (
            recent_rank,
            category,
            primary_label(entry).to_lowercase(),
            entry.path.clone(),
        )
    });
}

fn filter_prefix_indices(prefixes: &[PrefixEntry], needle: &str) -> Vec<usize> {
    prefixes
        .iter()
        .enumerate()
        .filter(|(_, entry)| matches_query(entry, needle))
        .map(|(ix, _)| ix)
        .collect()
}

fn matches_query(entry: &PrefixEntry, needle: &str) -> bool {
    needle.is_empty()
        || entry.name().to_lowercase().contains(needle)
        || entry.path.to_string_lossy().to_lowercase().contains(needle)
        || entry
            .games
            .iter()
            .any(|(_, title)| title.to_lowercase().contains(needle))
        || entry
            .former
            .iter()
            .any(|title| title.to_lowercase().contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{GameId, Runner};

    fn entry(path: &str, games: &[(&str, &str)], former: &[&str]) -> PrefixEntry {
        PrefixEntry {
            path: PathBuf::from(path),
            games: games
                .iter()
                .map(|(app, title)| (GameId::new(Runner::Sideload, *app), (*title).into()))
                .collect(),
            former: former.iter().map(|s| (*s).into()).collect(),
            is_default: false,
            is_launcher: false,
        }
    }

    #[test]
    fn long_links_are_shortened_for_the_picker() {
        assert_eq!(shown_link("ddnet:[::1]:8303"), "ddnet:[::1]:8303");
        let long = format!("someapp:{}", "é".repeat(400));
        let shown = shown_link(&long);
        assert_eq!(shown.chars().count(), LINK_SHOWN_CHARS + 1);
        assert!(shown.ends_with('…'));
        assert!(long.starts_with(shown.trim_end_matches('…')));
    }

    #[test]
    fn search_matches_game_titles_former_titles_and_prefix_names() {
        let mut launcher = entry("/prefixes/Battle.net", &[], &[]);
        launcher.is_launcher = true;
        let list = vec![
            entry("/prefixes/hades-pfx", &[("hades", "Hades")], &[]),
            entry("/prefixes/SilentHill2", &[], &["Silent Hill 2"]),
            launcher,
            entry("/prefixes/Sandbox", &[], &[]),
        ];
        assert_eq!(filter_prefix_indices(&list, "hades"), vec![0]);
        assert_eq!(filter_prefix_indices(&list, "silent hill"), vec![1]);
        assert_eq!(filter_prefix_indices(&list, "battle.net"), vec![2]);
        assert_eq!(filter_prefix_indices(&list, "sandbox"), vec![3]);
        assert_eq!(filter_prefix_indices(&list, ""), vec![0, 1, 2, 3]);
    }

    #[test]
    fn sorts_recent_games_before_other_installed_former_and_standalone() {
        let mut list = vec![
            entry("/prefixes/Standalone", &[], &[]),
            entry("/prefixes/Old", &[], &["Old Game"]),
            entry("/prefixes/Alpha", &[("alpha", "Alpha")], &[]),
            entry("/prefixes/Recent", &[("recent", "Zeta")], &[]),
        ];
        let recent = vec![GameId::new(Runner::Sideload, "recent").key()];
        sort_prefixes(&mut list, &recent);
        let names: Vec<String> = list.iter().map(PrefixEntry::name).collect();
        assert_eq!(names, ["Recent", "Alpha", "Old", "Standalone"]);
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn picker_refreshes_when_stores_finish_loading_after_cold_start(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        use irori_core::{
            DynStore, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
            InstallRequest, InstalledInfo, LaunchPlan, LaunchRequest, LoginFlow, OpContext,
            Outcome, RemoveArgs, Store, UpdateRequest, UserInfo, async_trait,
        };
        use irori_services::Backend;

        struct DelayedStore {
            ready: Arc<AtomicBool>,
            release: Arc<tokio::sync::Notify>,
            game: Arc<GameInfo>,
        }

        #[async_trait]
        impl Store for DelayedStore {
            fn runner(&self) -> Runner {
                Runner::Sideload
            }
            async fn init(&self) -> anyhow::Result<()> {
                self.release.notified().await;
                self.ready.store(true, Ordering::Release);
                Ok(())
            }
            fn user(&self) -> Option<UserInfo> {
                Some(UserInfo::default())
            }
            fn login_flow(&self) -> LoginFlow {
                LoginFlow::None
            }
            async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
                anyhow::bail!("not supported")
            }
            async fn logout(&self) -> anyhow::Result<()> {
                Ok(())
            }
            async fn refresh(&self, _: bool) -> anyhow::Result<()> {
                Ok(())
            }
            fn games(&self) -> Vec<Arc<GameInfo>> {
                if self.ready.load(Ordering::Acquire) {
                    vec![self.game.clone()]
                } else {
                    Vec::new()
                }
            }
            fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
                (self.ready.load(Ordering::Acquire) && app_name == self.game.app_name)
                    .then(|| self.game.clone())
            }
            async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
                Ok(ExtraInfo::default())
            }
            async fn install_info(
                &self,
                _: &str,
                _: InstallPlatform,
                _: &InstallInfoQuery,
            ) -> anyhow::Result<InstallInfo> {
                anyhow::bail!("unused in test")
            }
            async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
                Ok(Vec::new())
            }
            async fn install(
                &self,
                _: &str,
                _: &InstallRequest,
                _: OpContext,
            ) -> anyhow::Result<Outcome> {
                anyhow::bail!("unused in test")
            }
            async fn update(
                &self,
                _: &str,
                _: &UpdateRequest,
                _: OpContext,
            ) -> anyhow::Result<Outcome> {
                anyhow::bail!("unused in test")
            }
            async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
                anyhow::bail!("unused in test")
            }
            async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
                Ok(())
            }
            async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
                Ok(())
            }
            async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
                Ok(())
            }
            async fn launch(
                &self,
                _: &str,
                _: &LaunchRequest,
                _: OpContext,
            ) -> anyhow::Result<LaunchPlan> {
                anyhow::bail!("unused in test")
            }
        }

        let _root = crate::ui_tests::test_root();
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefix = tmp.path().join("ColdStartGame");
        std::fs::create_dir_all(prefix.join("drive_c")).expect("drive_c");
        std::fs::write(prefix.join("system.reg"), "").expect("system.reg");

        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: "cold-start-604".into(),
                title: "Cold Start Game".into(),
                is_installed: true,
                install: Some(InstalledInfo {
                    install_path: tmp.path().display().to_string(),
                    platform: InstallPlatform::Windows,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        );
        let id = game.id();
        let ready = Arc::new(AtomicBool::new(false));
        let release = Arc::new(tokio::sync::Notify::new());
        let store: DynStore = Arc::new(DelayedStore {
            ready: ready.clone(),
            release: release.clone(),
            game,
        });

        cx.executor().allow_parking();
        let b = Backend::start_for_tests(move |_, _| vec![store]).expect("backend");
        b.settings.set_game_value(
            &id,
            "winePrefix",
            Some(serde_json::json!(prefix.display().to_string())),
        );
        let shared = b.clone();
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(shared, cx);
            crate::init(cx);
        });

        let (_handle, picker) = cx.update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    WindowsFilePicker::new(Opened::File(tmp.path().join("Patch.exe")), window, cx)
                })
            })
            .expect("open window")
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        cx.run_until_parked();

        // Before the delayed store finishes, the cold-start game's prefix is not there yet.
        let before: Vec<String> = cx.update(|cx| {
            picker
                .read(cx)
                .prefixes
                .iter()
                .map(PrefixEntry::name)
                .collect()
        });
        assert!(
            !before.iter().any(|n| n == "ColdStartGame"),
            "store still blocked: {before:?}"
        );

        // Unblock the delayed store and wait for `stores_ready`.
        release.notify_one();
        assert!(
            b.runtime()
                .block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))),
            "delayed store finishes init"
        );
        // Pump the event bus and reload task.
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            cx.run_until_parked();
            let found = cx.update(|cx| {
                picker
                    .read(cx)
                    .prefixes
                    .iter()
                    .any(|p| p.name() == "ColdStartGame")
            });
            if found {
                break;
            }
        }

        let (names, chosen_name) = cx.update(|cx| {
            let p = picker.read(cx);
            let names = p.prefixes.iter().map(PrefixEntry::name).collect::<Vec<_>>();
            let chosen = p
                .chosen
                .as_ref()
                .and_then(|c| c.file_name())
                .map(|n| n.to_string_lossy().into_owned());
            (names, chosen)
        });
        assert!(
            names.iter().any(|n| n == "ColdStartGame"),
            "picker refreshed after store finished loading: {names:?}"
        );
        assert!(chosen_name.is_some(), "picker selected a visible prefix");
    }
}
