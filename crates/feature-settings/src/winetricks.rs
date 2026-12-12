//! Per-game Winetricks components: a searchable list of every verb
//! winetricks offers, with an install button each, plus the verbs already
//! installed in the game's prefix.
//!
//! The verb catalogue is listed once per process by running the winetricks
//! script Irori manages (`list-all`) against an empty scratch prefix, so
//! listing never touches a game's prefix.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::prefix_profiles::{
    PROFILE_GAMING_ID, PROFILE_NONE_ID, ResolvedPrefixProfile, missing_verbs, resolve_profile,
};
use irori_core::process::{self, CancellationToken, CommandSpec};
use irori_core::{GameId, Paths, StatusKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use crate::i18n::LanguageStamp;
use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel, muted,
    neutral_pill_tag, semantic_pill_tag,
};

/// Most frequently needed game runtimes surfaced as 1-click capsule chips above
/// the full winetricks search list.
const QUICK_VERBS: [(&str, &str); 5] = [
    ("vcrun2022", "settings.winetricks.quick.vcrun2022"),
    ("d3dcompiler_47", "settings.winetricks.quick.d3dcompiler_47"),
    ("d3dx9", "settings.winetricks.quick.d3dx9"),
    ("corefonts", "settings.winetricks.quick.corefonts"),
    ("faudio", "settings.winetricks.quick.faudio"),
];

/// Most rows rendered at once; the search narrows the rest.
const MAX_ROWS: usize = 15;

/// Winetricks verb categories offered for installation (benchmarks, games
/// and prefix verbs are left out).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum VerbCategory {
    Dlls,
    Fonts,
    Settings,
    Apps,
}

impl VerbCategory {
    pub(crate) const ALL: [VerbCategory; 4] = [
        VerbCategory::Dlls,
        VerbCategory::Fonts,
        VerbCategory::Settings,
        VerbCategory::Apps,
    ];

    /// The category of a `===== name =====` section header.
    fn from_header(name: &str) -> Option<Self> {
        match name {
            "dlls" => Some(VerbCategory::Dlls),
            "fonts" => Some(VerbCategory::Fonts),
            "settings" => Some(VerbCategory::Settings),
            "apps" => Some(VerbCategory::Apps),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            VerbCategory::Dlls => "settings.winetricks.category.dlls",
            VerbCategory::Fonts => "settings.winetricks.category.fonts",
            VerbCategory::Settings => "settings.winetricks.category.settings",
            VerbCategory::Apps => "settings.winetricks.category.apps",
        })
    }
}

/// One installable winetricks verb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WinetricksVerb {
    pub name: String,
    pub description: String,
    pub category: VerbCategory,
    /// Lowercased name and description, for search.
    haystack: String,
}

impl WinetricksVerb {
    fn new(name: &str, description: &str, category: VerbCategory) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            category,
            haystack: format!("{name}\n{description}").to_lowercase(),
        }
    }
}

/// Parse `winetricks list-all` output: `===== category =====` headers
/// followed by `verb   description [downloadable]` lines.
pub(crate) fn parse_list_all(output: &str) -> Vec<WinetricksVerb> {
    let mut verbs = Vec::new();
    let mut seen = HashSet::new();
    let mut category = None;
    for line in output.lines() {
        let line = line.trim();
        if let Some(header) = line
            .strip_prefix("=====")
            .and_then(|r| r.strip_suffix("====="))
        {
            category = VerbCategory::from_header(header.trim());
            continue;
        }
        let Some(cat) = category else { continue };
        if line.is_empty() || line.starts_with("Using winetricks") || line.starts_with("Executing ")
        {
            continue;
        }
        let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let mut description = rest.trim();
        for suffix in ["[downloadable]", "[cached]"] {
            description = description
                .strip_suffix(suffix)
                .unwrap_or(description)
                .trim();
        }
        if description.starts_with("Fake verb") || !seen.insert(name.to_string()) {
            continue;
        }
        verbs.push(WinetricksVerb::new(name, description, cat));
    }
    verbs
}

#[cfg(test)]
pub(crate) use irori_runtime::tools::parse_winetricks_log;

/// Indices of the verbs matching every token of `query` (case-insensitive,
/// name or description) in `category`; verbs whose name starts with the
/// first token come first.
pub(crate) fn filter_verbs(
    verbs: &[WinetricksVerb],
    query: &str,
    category: Option<VerbCategory>,
) -> Vec<usize> {
    let tokens: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut hits: Vec<(bool, usize)> = verbs
        .iter()
        .enumerate()
        .filter(|(_, v)| category.is_none_or(|c| v.category == c))
        .filter(|(_, v)| tokens.iter().all(|t| v.haystack.contains(t.as_str())))
        .map(|(i, v)| {
            let prefix = tokens
                .first()
                .is_some_and(|t| v.name.to_lowercase().starts_with(t.as_str()));
            (!prefix, i)
        })
        .collect();
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, i)| i).collect()
}

/// Process-wide verb catalogue (it doesn't depend on the game).
static CATALOG: Mutex<Option<Arc<Vec<WinetricksVerb>>>> = Mutex::new(None);

/// Drop the cached winetricks verb catalogue; the next dialog open re-queries it.
pub fn clear_catalog_cache() {
    if let Ok(mut guard) = CATALOG.lock() {
        *guard = None;
    }
}

pub(crate) fn cached_catalog() -> Option<Arc<Vec<WinetricksVerb>>> {
    CATALOG.lock().ok().and_then(|c| c.clone())
}

/// List every verb winetricks offers.
///
/// Errors carry `messages` (already translated, since this runs off the UI
/// thread): `[unavailable, timeout, failed, empty]`.
pub(crate) async fn list_verbs(messages: [SharedString; 4]) -> Result<Arc<Vec<WinetricksVerb>>> {
    if let Some(c) = cached_catalog() {
        return Ok(c);
    }
    let [unavailable, timeout, failed, empty] = messages;
    let script = irori_runtime::tools::ensure_winetricks(false)
        .await
        .context(unavailable)?;
    // An empty scratch prefix: listing must not touch (or create) a real one.
    let scratch = Paths::get().cache.join("winetricks-list");
    let spec = CommandSpec::new(script)
        .arg("list-all")
        .env("WINEPREFIX", scratch.to_string_lossy())
        .env("WINETRICKS_LATEST_VERSION_CHECK", "disabled")
        .env("WINEDEBUG", "-all");
    let output = tokio::time::timeout(Duration::from_secs(90), process::output(&spec))
        .await
        .context(timeout)?
        .context(failed)?;
    let verbs = parse_list_all(&output);
    if verbs.is_empty() {
        bail!("{empty}");
    }
    let verbs = Arc::new(verbs);
    if let Ok(mut c) = CATALOG.lock() {
        *c = Some(verbs.clone());
    }
    Ok(verbs)
}

enum Catalog {
    Idle,
    Loading,
    Ready(Arc<Vec<WinetricksVerb>>),
    Failed(SharedString),
}

/// Searchable winetricks verbs for one game's prefix.
pub(crate) struct WinetricksPanel {
    id: GameId,
    search: Entity<InputState>,
    query: String,
    category: Option<VerbCategory>,
    catalog: Catalog,
    /// Indices into the catalogue matching the query, recomputed only when
    /// the query, category or catalogue changes.
    filtered: Vec<usize>,
    installed: Vec<String>,
    installing: Option<String>,
    applying_profile: bool,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl WinetricksPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.winetricks.search_placeholder"))
        });
        let statuses = models(cx).statuses.clone();
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                    this.refilter();
                    cx.notify();
                }
            }),
            cx.observe(&statuses, |_, _, cx| cx.notify()),
            cx.observe(&settings, |_, _, cx| cx.notify()),
        ];
        Self {
            id,
            search,
            query: String::new(),
            category: None,
            catalog: Catalog::Idle,
            filtered: Vec::new(),
            installed: Vec::new(),
            installing: None,
            applying_profile: false,
            language: LanguageStamp::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Load the catalogue and installed verbs the first time the panel is
    /// shown.
    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.catalog, Catalog::Idle) {
            self.load_catalog(window, cx);
            self.load_installed(window, cx);
        }
    }

    fn load_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.catalog = Catalog::Loading;
        let messages = [
            t("settings.winetricks.error.unavailable"),
            t("settings.winetricks.error.timeout"),
            t("settings.winetricks.error.failed"),
            t("settings.winetricks.error.empty"),
        ];
        let task = irori_ui::run(cx, list_verbs(messages));
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.catalog = match result {
                    Ok(verbs) => Catalog::Ready(verbs),
                    Err(e) => Catalog::Failed(format!("{e:#}").into()),
                };
                this.refilter();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn load_installed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let missing = t("settings.error.game_missing");
        let task = irori_ui::run(cx, async move {
            let game = b.game(&id).context(missing)?;
            let prefix =
                irori_runtime::prefix_path(&b.settings.app(), &b.settings.game(&id), &game);
            Ok(irori_runtime::tools::read_winetricks_log(&prefix).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let installed = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.installed = installed;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn refilter(&mut self) {
        self.filtered = match &self.catalog {
            Catalog::Ready(verbs) => filter_verbs(verbs, &self.query, self.category),
            _ => Vec::new(),
        };
    }

    fn set_category(&mut self, category: Option<VerbCategory>, cx: &mut Context<Self>) {
        self.category = category;
        self.refilter();
        cx.notify();
    }

    fn busy(&self, cx: &Context<Self>) -> bool {
        self.installing.is_some()
            || self.applying_profile
            || models(cx).statuses.read(cx).kind(&self.id) == Some(StatusKind::Winetricks)
    }

    /// Profile offered by the 1-click chip: the game's configured profile when
    /// it has verbs, else the built-in Gaming profile.
    fn target_profile(&self, cx: &Context<Self>) -> ResolvedPrefixProfile {
        let b = backend(cx);
        let app = b.settings.app();
        let game = b.settings.game(&self.id);
        let configured = resolve_profile(&game.prefix_profile, &app.prefix_profiles);
        if configured.id == PROFILE_NONE_ID || configured.verbs.is_empty() {
            resolve_profile(PROFILE_GAMING_ID, &app.prefix_profiles)
        } else {
            configured
        }
    }

    fn apply_profile(
        &mut self,
        profile_id: String,
        profile_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy(cx) {
            return;
        }
        self.applying_profile = true;
        let b = backend(cx);
        let id = self.id.clone();
        let pid = profile_id.clone();
        let task = irori_ui::run(cx, async move {
            b.apply_prefix_profile(&id, &pid, CancellationToken::new())
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.applying_profile = false;
                match result {
                    Ok(report) if !report.has_failures() => window.push_notification(
                        Notification::success(t_args(
                            "settings.winetricks.profile_applied_notice",
                            &[("profile", &profile_name)],
                        )),
                        cx,
                    ),
                    Ok(report) => window.push_notification(
                        Notification::warning(t_args(
                            "settings.winetricks.profile_partial_notice",
                            &[
                                ("profile", &profile_name),
                                ("failed", &report.failed_verbs().join(", ")),
                            ],
                        )),
                        cx,
                    ),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t_args(
                            "settings.winetricks.profile_failed",
                            &[("profile", &profile_name)],
                        )),
                        cx,
                    ),
                }
                this.load_installed(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn install(&mut self, verb: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        self.installing = Some(verb.clone());
        let b = backend(cx);
        let id = self.id.clone();
        let v = verb.clone();
        let task = irori_ui::run(cx, async move {
            b.winetricks(&id, vec![v]).await?.check()?;
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.installing = None;
                match result {
                    Ok(()) => window.push_notification(
                        Notification::success(t_args(
                            "settings.winetricks.verb_installed",
                            &[("verb", &verb)],
                        )),
                        cx,
                    ),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t_args(
                            "settings.winetricks.install_failed",
                            &[("verb", &verb)],
                        )),
                        cx,
                    ),
                }
                this.load_installed(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_rows(&self, verbs: &[WinetricksVerb], cx: &mut Context<Self>) -> gpui_kit::Div {
        let theme = cx.theme();
        let (muted_fg, success) = (theme.muted_foreground, theme.success);
        let border = hairline_color(cx);
        let mono = theme.mono_font_family.clone();
        let busy = self.busy(cx);
        let installed: HashSet<&str> = self.installed.iter().map(String::as_str).collect();
        if self.filtered.is_empty() {
            return group_panel(cx).child(div().p_3().child(muted(
                t_args(
                    "settings.winetricks.no_match",
                    &[("query", self.query.trim())],
                ),
                cx,
            )));
        }
        let all = self.category.is_none();
        self.filtered
            .iter()
            .take(MAX_ROWS)
            .enumerate()
            .fold(group_panel(cx), |list, (row, &ix)| {
                let verb = &verbs[ix];
                let name = verb.name.clone();
                let is_installed = installed.contains(verb.name.as_str());
                let installing = self.installing.as_deref() == Some(verb.name.as_str());
                let action = if is_installed && !installing {
                    semantic_pill_tag(t("settings.winetricks.installed"), success, cx)
                        .into_any_element()
                } else {
                    Button::new(ElementId::Name(format!("winetricks-install-{name}").into()))
                        .xsmall()
                        .outline()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.common.install"))
                        .loading(installing)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.install(name.clone(), window, cx)
                        }))
                        .into_any_element()
                };
                list.child(
                    h_flex()
                        .id(ElementId::Name(format!("winetricks-row-{ix}").into()))
                        .gap_3()
                        .px_3()
                        .py_1p5()
                        .when(row > 0, |r| r.border_t_1().border_color(border))
                        .child(
                            div()
                                .w_32()
                                .flex_shrink_0()
                                .truncate()
                                .text_sm()
                                .font_family(mono.clone())
                                .child(verb.name.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(verb.description.clone()),
                        )
                        .when(all, |r| {
                            r.child(neutral_pill_tag(verb.category.label(), cx))
                        })
                        .child(div().flex_shrink_0().child(action)),
                )
            })
    }
}

impl Render for WinetricksPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                let placeholder = t("settings.winetricks.search_placeholder");
                this.search
                    .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            });
        }
        let busy = self.busy(cx);
        let theme = cx.theme();
        let success = theme.success;
        let success_fg = legible(
            success,
            &[theme.secondary, theme.background],
            TEXT_CONTRAST,
            cx,
        );
        let checked_pill = |label: SharedString| {
            h_flex()
                .flex_shrink_0()
                .whitespace_nowrap()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(success.opacity(0.14))
                .border_1()
                .border_color(success.opacity(0.35))
                .text_xs()
                .text_color(success_fg)
                .child(Icon::new(IconName::Check).xsmall())
                .child(label)
                .into_any_element()
        };
        let installed_set: HashSet<&str> = self.installed.iter().map(String::as_str).collect();
        let quick_runtimes = v_flex()
            .w_full()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("settings.winetricks.quick.label")),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_wrap()
                    .items_center()
                    .debug_selector(|| "winetricks-quick-runtimes".into())
                    .children(QUICK_VERBS.into_iter().map(|(verb, label_key)| {
                        let is_installed = installed_set.contains(verb);
                        let is_installing = self.installing.as_deref() == Some(verb);
                        let verb_owned = verb.to_string();
                        if is_installed && !is_installing {
                            checked_pill(t(label_key))
                        } else {
                            Button::new(ElementId::Name(format!("winetricks-quick-{verb}").into()))
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .loading(is_installing)
                                .disabled(busy)
                                .label(t(label_key))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.install(verb_owned.clone(), window, cx);
                                }))
                                .into_any_element()
                        }
                    })),
            );
        let cat_opts = std::iter::once(SegmentedOption {
            id: "winetricks-cat-all".into(),
            debug_id: "winetricks-cat-all".into(),
            label: t("settings.common.all"),
            tooltip: None,
            selected: self.category.is_none(),
            on_click: Box::new(cx.listener(|this, _, _, cx| this.set_category(None, cx))),
        })
        .chain(VerbCategory::ALL.into_iter().map(|c| {
            let id = format!("winetricks-cat-{c:?}");
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label: c.label(),
                tooltip: None,
                selected: self.category == Some(c),
                on_click: Box::new(
                    cx.listener(move |this, _, _, cx| this.set_category(Some(c), cx)),
                ),
            }
        }));
        let categories = capsule_choice(cat_opts, false, cx);
        let installed_line = if self.installed.is_empty() {
            t("settings.winetricks.installed_none")
        } else {
            t_args(
                "settings.winetricks.installed_list",
                &[("verbs", &self.installed.join(", "))],
            )
        };
        let profile = self.target_profile(cx);
        let missing = missing_verbs(&profile.verbs, &self.installed);
        let profile_chip = if missing.is_empty() && !self.applying_profile {
            checked_pill(t_args(
                "settings.winetricks.profile_applied_chip",
                &[("profile", &profile.name)],
            ))
        } else {
            let pid = profile.id.clone();
            let pname = profile.name.clone();
            let label = t_args(
                "settings.winetricks.apply_profile_chip",
                &[
                    ("profile", &profile.name),
                    ("missing", &missing.len().to_string()),
                ],
            );
            Button::new("winetricks-apply-profile")
                .debug_selector(|| "winetricks-apply-profile".into())
                .small()
                .primary()
                .rounded_full()
                .icon(IconName::Sparkles)
                .label(label)
                .loading(self.applying_profile)
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_profile(pid.clone(), pname.clone(), window, cx);
                }))
                .into_any_element()
        };
        let progress_label = if self.applying_profile {
            Some(t_args(
                "settings.winetricks.applying_profile",
                &[("profile", &profile.name)],
            ))
        } else {
            self.installing
                .as_deref()
                .map(|verb| t_args("settings.winetricks.installing", &[("verb", verb)]))
        };
        let progress = progress_label.map(|label| {
            let detail = models(cx)
                .statuses
                .read(cx)
                .get(&self.id)
                .and_then(|s| s.context.clone())
                .unwrap_or_default();
            h_flex()
                .gap_2()
                .text_sm()
                .child(Icon::new(IconName::LoaderCircle).small())
                .child(label)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail),
                )
        });
        let body = match &self.catalog {
            Catalog::Idle | Catalog::Loading => {
                muted(t("settings.winetricks.loading"), cx).into_any_element()
            }
            Catalog::Failed(e) => v_flex()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(e.clone()),
                )
                .child(
                    Button::new("winetricks-retry")
                        .small()
                        .outline()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RefreshCw)
                        .label(t("settings.common.try_again"))
                        .on_click(cx.listener(|this, _, window, cx| this.load_catalog(window, cx))),
                )
                .into_any_element(),
            Catalog::Ready(verbs) => {
                let verbs = verbs.clone();
                let shown = self.filtered.len().min(MAX_ROWS);
                let more = (self.filtered.len() > shown).then(|| {
                    muted(
                        t_args(
                            "settings.winetricks.showing",
                            &[
                                ("shown", &shown.to_string()),
                                ("total", &self.filtered.len().to_string()),
                            ],
                        ),
                        cx,
                    )
                    .text_xs()
                });
                v_flex()
                    .gap_2()
                    .child(self.render_rows(&verbs, cx))
                    .children(more)
                    .into_any_element()
            }
        };
        v_flex()
            .w_full()
            .gap_3()
            .child(quick_runtimes)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(profile_chip)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(muted(installed_line, cx).text_xs()),
                    ),
            )
            .children(progress)
            .child(
                capsule_input_shell(cx).w_full().child(
                    Input::new(&self.search)
                        .id("winetricks-search")
                        .appearance(false)
                        .aria_label(t("settings.winetricks.search_label"))
                        .prefix(Icon::new(IconName::Search).small())
                        .cleanable(true),
                ),
            )
            .child(categories)
            .child(body)
    }
}

#[cfg(test)]
mod tests;
