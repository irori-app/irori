//! Per-game Winetricks components: a searchable list of every verb
//! winetricks offers, with an install button each, plus the verbs already
//! installed in the game's prefix.
//!
//! The verb catalogue is listed once per process by running the winetricks
//! script Irori manages (`list-all`) against an empty scratch prefix, so
//! listing never touches a game's prefix.

mod actions;
use crate::prefix_profiles::PrefixProfilePicker;
use gpui_kit::component::Selectable as _;
use irori_services::games::ComponentPlan;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::prefix_profiles::{
    PROFILE_GAMING_ID, PROFILE_NONE_ID, ResolvedPrefixProfile, missing_verbs, resolve_profile,
};
use irori_core::process::{self, CommandSpec};
use irori_core::{GameId, Paths, StatusKind};
use irori_services::games::PrefixComponents as _;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::{UiColors, backend, models};

use irori_ui::i18n::LanguageStamp;
use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel, muted,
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
pub enum VerbCategory {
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
pub struct WinetricksVerb {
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
pub fn parse_list_all(output: &str) -> Vec<WinetricksVerb> {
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
pub fn filter_verbs(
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
pub struct WinetricksPanel {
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
    picker: Entity<PrefixProfilePicker>,
    pub separate_profile: bool,
    path: Option<PathBuf>,
    issue: Option<String>,
    selected: Vec<String>,
    selecting: bool,
    installed_only: bool,
    limit: usize,
    previous: Option<PathBuf>,
    generation: u64,
    review: Option<ComponentPlan>,
    recovery: Option<(ComponentPlan, bool, String)>,
    applying_profile: bool,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl WinetricksPanel {
    pub fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.winetricks.search_placeholder"))
        });
        let picker = cx.new(|cx| {
            let mut picker =
                PrefixProfilePicker::new(crate::ProfileTarget::Game(id.clone()), window, cx);
            let configured = backend(cx).settings.game(&id).prefix_profile;
            picker.preview = Some(if configured.is_empty() || configured == PROFILE_NONE_ID {
                PROFILE_GAMING_ID.to_string()
            } else {
                configured
            });
            picker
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
            cx.observe(&picker, |_, _, cx| cx.notify()),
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
            picker,
            separate_profile: false,
            path: None,
            issue: None,
            selected: Vec::new(),
            selecting: false,
            installed_only: false,
            limit: MAX_ROWS,
            previous: None,
            generation: 0,
            review: None,
            recovery: None,
            applying_profile: false,
            language: LanguageStamp::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Load the catalogue and installed verbs the first time the panel is
    /// shown.
    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.catalog, Catalog::Idle) {
            self.load_catalog(window, cx);
        }
        self.load_installed(window, cx);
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
        let (b, id) = (backend(cx), self.id.clone());
        self.generation += 1;
        let generation = self.generation;
        self.path = None;
        self.issue = None;
        self.installed.clear();
        let task = irori_ui::run(cx, async move {
            let path = b.component_prefix(&id)?;
            let log = irori_runtime::tools::checked_winetricks_log(&path).await?;
            let available = id.runner != irori_core::Runner::Steam
                || irori_runtime::protontricks::command().is_some();
            Ok((path, log, available))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match result {
                    Ok((path, log, available)) => {
                        if this.previous.as_ref() != Some(&path) {
                            this.selected.clear();
                            this.selecting = false;
                            this.recovery = None;
                            this.review = None;
                            this.previous = Some(path.clone());
                        }
                        if available {
                            this.path = Some(path);
                        } else {
                            this.issue = Some(t("settings.compat.missing_tool").to_string());
                        }
                        this.installed = log;
                    }
                    Err(e) => this.issue = Some(format!("{e:#}")),
                }
                this.refilter();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn refilter(&mut self) {
        self.filter_history();
        self.limit = MAX_ROWS;
        self.filtered = match &self.catalog {
            Catalog::Ready(verbs) => filter_verbs(verbs, &self.query, self.category)
                .into_iter()
                .filter(|&i| {
                    let v = &verbs[i];
                    let quick =
                        self.show_quick() && QUICK_VERBS.iter().any(|(code, _)| *code == v.name);
                    !quick
                        && (!self.installed_only
                            || (v.category != VerbCategory::Settings
                                && self.installed.contains(&v.name)))
                })
                .collect(),
            _ => Vec::new(),
        };
    }

    fn set_category(&mut self, category: Option<VerbCategory>, cx: &mut Context<Self>) {
        self.installed_only = false;
        self.category = category;
        self.refilter();
        cx.notify();
    }

    fn busy(&self, cx: &Context<Self>) -> bool {
        self.review.is_some()
            || self.recovery.is_some()
            || self.path.is_none()
            || self.installing.is_some()
            || self.applying_profile
            || models(cx).statuses.read(cx).kind(&self.id) == Some(StatusKind::Winetricks)
    }

    /// Profile offered by the 1-click chip: the game's configured profile when
    /// it has verbs, else the built-in Gaming profile.
    fn target_profile(&self, cx: &Context<Self>) -> ResolvedPrefixProfile {
        let b = backend(cx);
        let app = b.settings.app();
        let configured = resolve_profile(
            &self.picker.read(cx).active_profile_id(cx),
            &app.prefix_profiles,
        );
        if configured.id == PROFILE_NONE_ID || configured.verbs.is_empty() {
            resolve_profile(PROFILE_GAMING_ID, &app.prefix_profiles)
        } else {
            configured
        }
    }

    fn show_quick(&self) -> bool {
        self.query.trim().is_empty() && self.category.is_none() && !self.installed_only
    }

    fn render_rows(&self, verbs: &[WinetricksVerb], cx: &mut Context<Self>) -> gpui_kit::Div {
        let c = UiColors::of(cx);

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
        self.filtered.iter().take(self.limit).enumerate().fold(
            group_panel(cx),
            |list, (row, &ix)| {
                let verb = &verbs[ix];
                let name = verb.name.clone();
                let is_installed = verb.category != VerbCategory::Settings
                    && installed.contains(verb.name.as_str());
                let installing = self.installing.as_deref() == Some(verb.name.as_str());
                let action = if is_installed && !installing {
                    Pill::tonal(t("settings.winetricks.installed"), PillTone::Success)
                        .into_any_element()
                } else {
                    Button::new(ElementId::Name(format!("winetricks-install-{name}").into()))
                        .xsmall()
                        .outline()
                        .rounded(CAPSULE_RADIUS)
                        .icon(if self.selected.contains(&name) {
                            IconName::Check
                        } else if self.selecting {
                            IconName::Plus
                        } else {
                            IconName::Download
                        })
                        .label(if self.selecting {
                            if self.selected.contains(&name) {
                                t("settings.common.remove")
                            } else {
                                t("settings.common.add")
                            }
                        } else if verb.category == VerbCategory::Settings {
                            t("settings.compat.apply")
                        } else {
                            t("settings.common.install")
                        })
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
                        .when(row > 0, |r| r.border_t_1().border_color(c.hairline))
                        .child(Icon::new(IconName::Package).small())
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().font_medium().truncate().child(
                                    if verb.description.is_empty() {
                                        verb.name.clone()
                                    } else {
                                        verb.description.clone()
                                    },
                                ))
                                .child(div().text_xs().truncate().text_color(c.muted).child(
                                    if all {
                                        format!("{} · {}", verb.name, verb.category.label())
                                    } else {
                                        verb.name.clone()
                                    },
                                )),
                        )
                        .child(div().flex_shrink_0().child(action)),
                )
            },
        )
    }
}

impl WinetricksPanel {
    fn quick_components(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let busy = self.busy(cx);
        let c = UiColors::of(cx);
        let mut quick = group_panel(cx)
            .debug_selector(|| "winetricks-quick-runtimes".into())
            .child(
                div()
                    .p_2()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.winetricks.quick.label")),
            );
        for (code, key) in QUICK_VERBS {
            let selected = self.selected.iter().any(|s| s == code);
            quick = quick.child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(Icon::new(IconName::Package).small())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_medium().child(t(key)))
                            .child(div().text_xs().text_color(c.muted).child(code)),
                    )
                    .child(if self.installed.iter().any(|s| s == code) {
                        Pill::tonal(t("settings.winetricks.installed"), PillTone::Success)
                            .icon(IconName::Check)
                            .into_any_element()
                    } else {
                        Button::new(ElementId::Name(format!("winetricks-quick-{code}").into()))
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(if selected {
                                IconName::Check
                            } else if self.selecting {
                                IconName::Plus
                            } else {
                                IconName::Download
                            })
                            .loading(self.installing.as_deref() == Some(code))
                            .disabled(busy)
                            .label(t(if selected {
                                "settings.common.remove"
                            } else if self.selecting {
                                "settings.common.add"
                            } else {
                                "settings.common.install"
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.install(code.to_string(), w, cx)
                            }))
                            .into_any_element()
                    }),
            );
        }
        quick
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
        let c = UiColors::of(cx);
        let quick = self.quick_components(cx);
        let cat_opts = std::iter::once(SegmentedOption {
            id: "winetricks-cat-all".into(),
            debug_id: "winetricks-cat-all".into(),
            label: t("settings.common.all"),
            tooltip: None,
            selected: self.category.is_none() && !self.installed_only,
            on_click: Box::new(cx.listener(|this, _, _, cx| this.set_category(None, cx))),
        })
        .chain(VerbCategory::ALL.into_iter().map(|cat| {
            let id = format!("winetricks-cat-{cat:?}");
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label: cat.label(),
                tooltip: None,
                selected: self.category == Some(cat),
                on_click: Box::new(
                    cx.listener(move |this, _, _, cx| this.set_category(Some(cat), cx)),
                ),
            }
        }));
        let categories = capsule_choice(cat_opts, false, cx);
        let profile = self.target_profile(cx);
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
                        .text_color(c.muted)
                        .child(detail),
                )
        });
        let body = match &self.catalog {
            Catalog::Idle | Catalog::Loading => {
                muted(t("settings.winetricks.loading"), cx).into_any_element()
            }
            Catalog::Failed(e) => v_flex()
                .gap_2()
                .child(div().text_sm().text_color(c.danger).child(e.clone()))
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
                let shown = self.filtered.len().min(self.limit);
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
                    .children(more.map(|msg| {
                        h_flex().flex_wrap().gap_2().child(msg).child(
                            Button::new("more-verbs")
                                .outline()
                                .small()
                                .label(t("settings.compat.more"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.limit += MAX_ROWS;
                                    cx.notify();
                                })),
                        )
                    }))
                    .into_any_element()
            }
        };
        let mut content = v_flex().w_full().gap_3();
        if !self.separate_profile {
            content = content.child(self.profile_card(cx));
        }
        content = content.children(self.feedback(cx)).children(progress);
        content
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        capsule_input_shell(cx).flex_1().min_w_0().child(
                            Input::new(&self.search)
                                .id("winetricks-search")
                                .appearance(false)
                                .aria_label(t("settings.winetricks.search_label"))
                                .prefix(Icon::new(IconName::Search).small())
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("select-verbs")
                            .small()
                            .outline()
                            .rounded_full()
                            .disabled(busy)
                            .label(t(if self.selecting {
                                "settings.common.cancel"
                            } else {
                                "settings.compat.select"
                            }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selecting = !this.selecting;
                                this.selected.clear();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex().gap_2().flex_wrap().child(categories).child(
                    Button::new("installed-verbs")
                        .small()
                        .outline()
                        .rounded_full()
                        .selected(self.installed_only)
                        .tooltip(if self.installed.is_empty() {
                            t("settings.winetricks.installed_none")
                        } else {
                            t_args(
                                "settings.winetricks.installed_list",
                                &[("verbs", &self.installed.join(", "))],
                            )
                        })
                        .label(format!(
                            "{} · {}",
                            t("settings.winetricks.installed"),
                            self.installed.len()
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.category = None;
                            this.installed_only = !this.installed_only;
                            this.refilter();
                            cx.notify();
                        })),
                ),
            )
            .when(self.show_quick(), |v| v.child(quick))
            .child(muted(t("settings.tools.group.winetricks"), cx).text_xs())
            .child(body)
    }
}

#[cfg(test)]
mod tests;
