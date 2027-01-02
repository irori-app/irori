//! Unified Addons Settings screen combining declarative Theme & Layout Packs
//! and Functional Extensions / Custom Store Adapters.

mod actions;
pub(crate) mod gallery;
mod rows;
pub(crate) mod runtime;
#[cfg(test)]
mod search_tests;
pub(crate) mod workshop;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Entity};
use irori_ui::{components::icon_capsule, i18n::LanguageStamp};
type Browse = Rc<dyn Fn(String, AddonsTab, &mut Window, &mut App)>;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, rems,
};
use irori_ui::components::{
    CAPSULE_RADIUS, CapsuleTab, CapsuleTabs, EmptyState, PageHeader, Pill, PillTone, SectionCard,
    status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use crate::model::{AddonsSnapshot, AddonsTab};
use crate::ops;

const ADDONS_MAX_WIDTH_REM: f32 = 64.0;

struct AddonsRefreshSignal(gpui_kit::Entity<u64>);
impl gpui_kit::Global for AddonsRefreshSignal {}

pub(crate) fn refresh_signal(cx: &mut gpui_kit::App) -> gpui_kit::Entity<u64> {
    if let Some(sig) = cx.try_global::<AddonsRefreshSignal>() {
        return sig.0.clone();
    }
    let ent = gpui_kit::AppContext::new(cx, |_| 0u64);
    cx.set_global(AddonsRefreshSignal(ent.clone()));
    ent
}

/// Notify any mounted [`AddonsView`] to reload (e.g. after approving an
/// ephemeral `--ext-dev` session extension that does not touch `settings.json`).
pub(crate) fn notify_addons_changed(cx: &mut gpui_kit::App) {
    crate::slot_host::refresh_potential_slots(cx);
    crate::ext_collections::sync_registered_extensions(cx);
    notify_inventory_changed(cx);
}

pub(crate) fn notify_inventory_changed(cx: &mut gpui_kit::App) {
    let ent = refresh_signal(cx);
    ent.update(cx, |n, cx| {
        *n = n.wrapping_add(1);
        cx.notify();
    });
}

/// Unified Addons screen hosted inside `SettingsView` (`SettingsSection::Addons`).
pub struct AddonsView {
    pub(crate) browse: Option<Browse>,
    query: Entity<InputState>,
    language: LanguageStamp,
    checking: bool,
    featured: Option<usize>,
    selected: Option<String>,
    pub(super) tab: AddonsTab,
    pub(super) snapshot: AddonsSnapshot,
    pub(super) loading: bool,
    load_generation: u64,
    pub(super) busy_id: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl AddonsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings_model = models(cx).settings.clone();
        let sub = cx.observe_in(&settings_model, window, |this, _, window, cx| {
            this.refresh_snapshot(window, cx);
        });
        let signal = refresh_signal(cx);
        let dev_sub = cx.observe_in(&signal, window, |this, _, window, cx| {
            this.refresh_snapshot(window, cx);
        });
        let query = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("settings.addons.runtime.search")));
        let input_sub = cx.subscribe_in(&query, window, |this, _, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.featured = None;
                cx.notify();
            }
        });
        let mut this = Self {
            query,
            language: LanguageStamp::new(),
            checking: false,
            featured: None,
            selected: None,
            browse: None,
            tab: AddonsTab::All,
            snapshot: AddonsSnapshot::default(),
            loading: true,
            load_generation: 0,
            busy_id: None,
            _subscriptions: vec![sub, dev_sub, input_sub],
        };
        this.refresh_snapshot(window, cx);
        this
    }

    /// Current filter tab (exposed for tests).
    pub fn tab(&self) -> AddonsTab {
        self.tab
    }

    /// Current loaded snapshot (exposed for tests).
    pub fn snapshot(&self) -> &AddonsSnapshot {
        &self.snapshot
    }

    pub fn set_tab(&mut self, tab: AddonsTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            cx.notify();
        }
    }

    /// Explicit user or development reload. Ordinary settings notifications
    /// reuse the cached inventory without touching the filesystem again.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        backend(cx).packs.invalidate_inventory();
        self.refresh_snapshot(window, cx);
    }

    fn refresh_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        self.loading = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(ops::load_snapshot(b).await) });
        cx.spawn_in(window, async move |this, cx| {
            let snap = task.await.unwrap_or_default();
            let update_res = this.update(cx, |this, cx| {
                if this.load_generation != generation {
                    return;
                }
                this.snapshot = snap;
                this.loading = false;
                cx.notify();
            });
            if let Err(e) = update_res {
                tracing::debug!("addons view dropped before reload completed: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn reload_callback(
        &self,
        cx: &Context<Self>,
    ) -> crate::consent_modal::OnAddonsChanged {
        let weak = cx.entity().downgrade();
        Rc::new(move |window, cx| {
            crate::ext_collections::sync_registered_extensions(cx);
            if let Err(e) = weak.update(cx, |this, cx| this.refresh_snapshot(window, cx)) {
                tracing::debug!("addons view dropped before callback reload: {e:#}");
            }
        })
    }
}

impl AddonsView {
    fn header_actions(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let header_actions = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                Button::new("addons-install-folder")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::FolderOpen)
                    .label(t("settings.addons.action.install_folder"))
                    .on_click(cx.listener(|this, _, w, cx| this.pick_local(true, w, cx))),
            )
            .child(
                Button::new("addons-install-archive")
                    .debug_selector(|| "addons-install-archive".into())
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Plus)
                    .label(t("settings.addons.action.install_file"))
                    .on_click(cx.listener(|this, _, w, cx| this.pick_local(false, w, cx))),
            );

        header_actions.child(
            Button::new("addons-create-extension")
                .small()
                .outline()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::BookOpen)
                .label(t("settings.addons.runtime.create"))
                .on_click(
                    cx.listener(|_, _, w, cx| workshop::open_studio(cx.weak_entity(), None, w, cx)),
                ),
        )
    }
    fn filter_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ext_count = self.snapshot.extensions.len();
        let pack_count = self.snapshot.packs.len();
        let total_count = self.snapshot.total_count();

        CapsuleTabs::new("addons-filter-tabs")
            .selected_index(self.tab.index())
            .children([
                CapsuleTab::new(t("settings.addons.tab.all"))
                    .icon(IconName::Layers)
                    .opt_suffix(
                        (total_count > 0).then(|| {
                            Pill::neutral(total_count.to_string().into()).into_any_element()
                        }),
                    ),
                CapsuleTab::new(t("settings.addons.tab.extensions"))
                    .icon(IconName::Puzzle)
                    .opt_suffix(
                        (ext_count > 0).then(|| {
                            Pill::neutral(ext_count.to_string().into()).into_any_element()
                        }),
                    ),
                CapsuleTab::new(t("settings.addons.tab.packs"))
                    .icon(IconName::Palette)
                    .opt_suffix(
                        (pack_count > 0).then(|| {
                            Pill::neutral(pack_count.to_string().into()).into_any_element()
                        }),
                    ),
            ])
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.set_tab(AddonsTab::from_index(*ix), cx);
            }))
    }
}

impl AddonsView {
    fn extension_section(
        &self,
        extensions: &[&irori_extensions::InstalledExtensionInfo],
        wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<AnyElement> = extensions
            .iter()
            .enumerate()
            .map(|(ix, ext)| self.render_extension_row(ext, ix, cx))
            .collect();
        let rows = SectionCard::new()
            .id("addons-extensions-card".into())
            .debug_selector("addons-extensions-card".into())
            .first(true)
            .title(t("settings.addons.section.extensions"))
            .rows(rows);
        let active = extensions
            .iter()
            .find(|ext| Some(&ext.manifest.id) == self.selected.as_ref())
            .or_else(|| extensions.first());
        if self.tab == AddonsTab::Extensions
            && let Some(ext) = active
        {
            if !wide {
                return v_flex()
                    .w_full()
                    .gap_2()
                    .child(rows)
                    .child(self.details(ext, false, cx))
                    .into_any_element();
            }
            h_flex()
                .w_full()
                .gap_3()
                .items_start()
                .child(div().flex_1().min_w_0().child(rows))
                .child(self.details(ext, true, cx))
                .into_any_element()
        } else {
            rows.into_any_element()
        }
    }
}
// Size the empty field for the translated hint. The existing wrapping row
// can then move it below the tabs only when they no longer fit together.
fn search_width(window: &Window, label: gpui_kit::SharedString) -> f32 {
    let run = window.text_style().to_run(label.len());
    let rem = window.rem_size();
    let hint = window
        .text_system()
        .shape_line(label, rem * 0.875, &[run], None);
    // Capsule padding, search icon, gap and the input caret.
    (hint.width / rem + 3.5).clamp(10., 24.)
}

impl Render for AddonsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hairline = hairline_color(cx);
        let search = search_width(window, t("settings.addons.runtime.search"));
        if self.language.changed() {
            self.query.update(cx, |s, cx| {
                s.set_placeholder(t("settings.addons.runtime.search"), window, cx)
            });
        }
        let query = self.query.read(cx).value();
        let extensions = self.snapshot.filtered_extensions(self.tab, &query);
        let packs = self.snapshot.filtered_packs(self.tab, &query);
        let ks_count = self.snapshot.kill_switch_count();

        let mut body = v_flex().w_full().gap_4();

        if self.snapshot.suppressed {
            body = body.child(status_banner(
                "addons-safe-mode-banner".into(),
                IconName::ShieldAlert,
                PillTone::Warning,
                t("settings.addons.safe_mode.banner"),
                None,
                cx,
            ));
        }

        if !self.snapshot.suppressed
            && let Some(issue) = backend(cx).ext_host.host_failure()
        {
            body = body.child(self.runtime_notice(issue, cx));
        }
        if ks_count > 0 {
            let ks_msg = if ks_count == 1 {
                t("settings.addons.kill_switch.banner_one")
            } else {
                t_args(
                    "settings.addons.kill_switch.banner_other",
                    &[("count", &ks_count.to_string())],
                )
            };
            body = body.child(status_banner(
                "addons-kill-switch-banner".into(),
                IconName::TriangleAlert,
                PillTone::Danger,
                ks_msg,
                None,
                cx,
            ));
        }

        body = body.children(crate::slot_host::desk_policy::render_hidden_recovery_banner(cx));
        let wide = crate::slots_prefs::viewport_width_rems(window) >= 67.;
        let show = !self.loading && !self.snapshot.suppressed && self.tab != AddonsTab::Packs;
        let picks = if show {
            gallery::matching(&query)
        } else {
            Vec::new()
        };
        let found = !picks.is_empty() && !query.trim().is_empty();
        if !picks.is_empty() {
            body = body.child(self.gallery(wide, found, &picks, cx));
        }
        if extensions.is_empty() && packs.is_empty() && !self.loading && picks.is_empty() {
            let filtered = !query.trim().is_empty();
            let title = if filtered {
                t("manage.addons.catalog.empty_filtered")
            } else {
                match self.tab {
                    AddonsTab::Extensions => t("settings.addons.runtime.no_extensions"),
                    AddonsTab::Packs => t("settings.addons.runtime.no_packs"),
                    AddonsTab::All => t("settings.addons.empty.title"),
                }
            };
            let mut empty = EmptyState::new(IconName::Puzzle, title);
            // Local import stays in the header. A clean profile can go
            // straight to discovery and retain the task it already typed.
            let configured =
                option_env!("IRORI_ADDONS_ROOT_JSON").is_some_and(|root| !root.trim().is_empty());
            if show
                && (configured || self.tab == AddonsTab::Extensions)
                && let Some(browse) = self.browse.clone()
            {
                let tab = self.tab;
                let label = if filtered {
                    t("manage.addons.catalog.search_tooltip")
                } else {
                    t("addons.lab.catalog")
                };
                empty = empty.action(
                    Button::new("addons-browse-extensions")
                        .primary()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Globe)
                        .label(label)
                        .on_click(move |_, w, cx| browse(query.trim().to_owned(), tab, w, cx)),
                );
            } else if !filtered {
                empty = empty
                    .description(t("settings.addons.empty.description"))
                    .action(
                        Button::new("addons-empty-install")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Plus)
                            .label(t("settings.addons.action.install_file"))
                            .on_click(cx.listener(|this, _, w, cx| this.pick_local(false, w, cx))),
                    );
            }
            body = body.child(empty);
        } else {
            if !extensions.is_empty() {
                body = body.child(self.extension_section(&extensions, wide, cx));
            }
            if !packs.is_empty() {
                let rows: Vec<AnyElement> = packs
                    .iter()
                    .enumerate()
                    .map(|(ix, pack)| self.render_pack_row(pack, ix, cx))
                    .collect();
                body = body.child(
                    SectionCard::new()
                        .id("addons-packs-card".into())
                        .debug_selector("addons-packs-card".into())
                        .first(extensions.is_empty())
                        .title(t("settings.addons.section.packs"))
                        .rows(rows),
                );
            }
        }

        v_flex()
            .id("addons-view")
            .debug_selector(|| "addons-view".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(hairline)
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(rems(ADDONS_MAX_WIDTH_REM))
                            .px_5()
                            .pt_4()
                            .pb_2()
                            .gap_2()
                            .child(
                                PageHeader::new(t("settings.page.addons"))
                                    .action(self.header_actions(cx)),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(self.filter_tabs(cx))
                                    .child(
                                        div()
                                            .id("addons-search")
                                            .debug_selector(|| "addons-search".into())
                                            .flex_1()
                                            .min_w(rems(search))
                                            .max_w(rems(search.max(20.)))
                                            .child(icon_capsule(
                                                &self.query,
                                                IconName::Search,
                                                true,
                                                true,
                                                window,
                                                cx,
                                            )),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .id("addons-content")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(rems(ADDONS_MAX_WIDTH_REM))
                            .px_5()
                            .pt_4()
                            .pb_10()
                            .child(body),
                    ),
            )
    }
}
