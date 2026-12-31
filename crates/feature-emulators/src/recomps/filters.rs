//! Draft platform and availability filters. Closing the dialog discards the draft.
use super::actions::is_installable_candidate;
use super::popovers::native_filter_label;
use super::query::{FilterState, StoreSnapshot, matching_groups};
use super::toolbar::count_chip;
use super::{PAGE, RecompsSection};
use crate::common::{cap_btn, capsule_input, heading_xs, row_between, tonal_pill_surface};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, WeakEntity, Window, div, rems,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, SystemLogo, clamped_modal_width,
    open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::CatalogSource;
use irori_ui::style::{max_h_scroll, visible_size};
use irori_ui::theme::UiColors;
use std::rc::Rc;

const ALL_SOURCES: [CatalogSource; 3] = [
    CatalogSource::RecompLauncher,
    CatalogSource::Quiver,
    CatalogSource::Unbaked,
];

const FILTER_WIDTH: f32 = 64.;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    All,
    Family(Family),
    Consoles,
}
impl Category {
    fn includes(self, id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Family(group) => family(id) == group,
            Self::Consoles => {
                !matches!(family(id), Family::Pc | Family::Other)
                    || matches!(id, "atari2600" | "cdi" | "pce")
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Pc,
    Nintendo,
    PlayStation,
    Xbox,
    Sega,
    Other,
}

impl Family {
    const ALL: [Self; 6] = [
        Self::Pc,
        Self::Nintendo,
        Self::PlayStation,
        Self::Xbox,
        Self::Sega,
        Self::Other,
    ];

    fn label(self) -> SharedString {
        match self {
            Self::Pc => t("manage.recomps.scope.pc"),
            Self::Nintendo => "Nintendo".into(),
            Self::PlayStation => "PlayStation".into(),
            Self::Xbox => "Xbox".into(),
            Self::Sega => "Sega".into(),
            Self::Other => t("manage.recomps.filters.other"),
        }
    }
}

fn family(id: &str) -> Family {
    match id {
        "pc" => Family::Pc,
        "n64" | "switch" | "switch2" | "gc" | "wii" | "wiiu" | "snes" | "nes" | "gb" | "gbc"
        | "gba" | "ds" | "3ds" | "vb" => Family::Nintendo,
        "ps1" | "ps2" | "ps3" | "ps4" | "ps5" | "psp" | "vita" => Family::PlayStation,
        "x360" | "xbox" | "xseries" | "xone" => Family::Xbox,
        "dc" | "genesis" | "saturn" | "gg" | "s32x" => Family::Sega,
        _ => Family::Other,
    }
}
fn logo_id(id: &str) -> &str {
    match id {
        "ps1" => "psx",
        "gc" => "gamecube",
        "ds" => "nds",
        "vb" => "virtualboy",
        "vita" => "psvita",
        "dc" => "dreamcast",
        "gg" => "gamegear",
        "s32x" => "32x",
        "x360" => "xbox360",
        "xone" | "xseries" => "xbox",
        _ => id,
    }
}

struct GroupFacts {
    origin: Option<String>,
    native: bool,
    installable: bool,
    sources: Vec<CatalogSource>,
}

impl GroupFacts {
    fn from_group(g: &super::DisplayGroup) -> Self {
        let mut sources = Vec::new();
        let mut installable = false;
        for e in std::iter::once(&g.primary).chain(g.alternatives.iter()) {
            if is_installable_candidate(e) {
                installable = true;
            }
            for &s in &e.sources {
                if !sources.contains(&s) {
                    sources.push(s);
                }
            }
        }
        Self {
            origin: g.primary.origin.as_deref().map(str::to_ascii_lowercase),
            native: super::is_native_on_host(&g.primary),
            installable,
            sources,
        }
    }
}

#[derive(Default)]
struct Counts {
    by_origin: std::collections::HashMap<String, usize>,
    by_source: std::collections::HashMap<CatalogSource, usize>,
    all: usize,
}
impl Counts {
    fn compute(
        facts: &[GroupFacts],
        native_only: bool,
        installable_only: bool,
        selected_sources: &[CatalogSource],
    ) -> Self {
        let mut out = Self::default();
        for f in facts {
            if native_only && !f.native {
                continue;
            }
            if installable_only && !f.installable {
                continue;
            }
            for &s in &f.sources {
                *out.by_source.entry(s).or_default() += 1;
            }
            if !selected_sources.is_empty()
                && !f.sources.iter().any(|s| selected_sources.contains(s))
            {
                continue;
            }
            out.all += 1;
            if let Some(id) = &f.origin {
                *out.by_origin.entry(id.clone()).or_default() += 1;
            }
        }
        out
    }
}

struct Filters {
    available_facts: Vec<GroupFacts>,
    upcoming_facts: Vec<GroupFacts>,
    parent: WeakEntity<RecompsSection>,
    search: Entity<InputState>,
    _sub: Subscription,
    origins: Vec<String>,
    sources: Vec<CatalogSource>,
    native: bool,
    installable_only: bool,
    soon: bool,
    category: Category,
}
impl RecompsSection {
    pub(super) fn render_filters_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.selected_origins.len()
            + self.selected_sources.len()
            + usize::from(self.coming_soon_only)
            + usize::from(self.native_only && !self.coming_soon_only)
            + usize::from(!self.installable_only && !self.coming_soon_only);
        let label = if count == 0 {
            t("manage.recomps.filters.title")
        } else {
            t_args(
                "manage.recomps.filters.title_count",
                &[("count", &count.to_string())],
            )
        };
        CapsuleBtn {
            debug_id: Some("recomp-filters-trigger".into()),
            ..cap_btn(
                "recomp-filters-trigger",
                if count > 0 {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
                Some(IconName::SlidersHorizontal),
                label,
                cx.listener(|this, _, w, cx| this.open_filters(w, cx)),
            )
        }
        .into_any_element()
    }
    fn open_filters(&self, w: &mut Window, cx: &mut Context<Self>) {
        let parent = cx.entity().downgrade();
        // Snapshot lightweight group facts once per dialog, not on each search keystroke or hover.
        let snap = StoreSnapshot::capture(cx, &self.detected_copies, &self.favorites);
        let filter = FilterState {
            selected_origins: &[],
            selected_sources: &[],
            query: &self.query,
            sort: self.sort,
            native_only: false,
            installable_only: false,
        };
        let mut available_facts = Vec::new();
        let mut upcoming_facts = Vec::new();
        for g in matching_groups(&self.groups, &self.origin_names, &filter) {
            if (self.ready_only && !snap.group_has_copy(g))
                || (self.favorites_only && !snap.group_is_favorite(g))
            {
                continue;
            }
            available_facts.push(GroupFacts::from_group(g));
        }
        for g in matching_groups(&self.soon_groups, &self.origin_names, &filter) {
            if !self.favorites_only || snap.group_is_favorite(g) {
                upcoming_facts.push(GroupFacts::from_group(g));
            }
        }
        let view = cx.new(|cx| {
            let search =
                cx.new(|cx| InputState::new(w, cx).placeholder(t("manage.recomps.filters.search")));
            let sub = cx.subscribe(&search, |this: &mut Filters, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.category = Category::All;
                    cx.notify();
                }
            });
            Filters {
                available_facts,
                upcoming_facts,
                parent,
                search,
                _sub: sub,
                origins: self.selected_origins.clone(),
                sources: self.selected_sources.clone(),
                native: self.native_only,
                installable_only: self.installable_only,
                soon: self.coming_soon_only,
                category: Category::All,
            }
        });
        open_modal_shell(
            ModalShellSpec::new(t("manage.recomps.filters.title"), FILTER_WIDTH),
            Rc::new(move |_, _| view.clone().into_any_element()),
            None,
            w,
            cx,
        );
    }
}
impl Filters {
    fn apply(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.parent
            .update(cx, |page, cx| {
                page.selected_origins = self.origins.clone();
                page.selected_sources = self.sources.clone();
                page.coming_soon_only = self.soon;
                if self.soon {
                    page.ready_only = false;
                }
                page.native_only = self.native;
                page.installable_only = self.installable_only;
                page.visible = PAGE;
                page.persist_prefs(cx);
                cx.notify();
            })
            .ok();
        w.close_dialog(cx);
    }
    fn filter_tools(
        &self,
        soon_count: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        let mut tools = h_flex().w_full().flex_wrap().items_center().gap_2().child(
            div().flex_1().min_w(rems(10.)).child(capsule_input(
                &self.search,
                Some(
                    Icon::new(IconName::Search)
                        .small()
                        .text_color(c.muted)
                        .into_any_element(),
                ),
                true,
                true,
                w,
                cx,
            )),
        );
        if !self.soon {
            tools = tools.child(self.tab(
                "recomp-installable-only",
                t("manage.recomps.filter.installable_only"),
                self.installable_only,
                |s| s.installable_only = !s.installable_only,
                cx,
            ));
        }
        if soon_count > 0 {
            tools = tools.child(self.tab(
                "recomp-scope-soon",
                t_args(
                    "manage.recomps.scope.coming_soon",
                    &[("count", &soon_count.to_string())],
                ),
                self.soon,
                |s| {
                    s.soon = !s.soon;
                    s.category = Category::All;
                },
                cx,
            ));
        }
        if !cfg!(windows) && !self.soon {
            tools = tools.child(self.tab(
                "recomp-native-only",
                native_filter_label(),
                self.native,
                |s| s.native = !s.native,
                cx,
            ));
        }
        tools
    }
    fn source_row(&self, summary: &Counts, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let pills: Vec<AnyElement> = ALL_SOURCES
            .into_iter()
            .filter_map(|src| {
                let count = summary.by_source.get(&src).copied().unwrap_or(0);
                let active = self.sources.contains(&src);
                if count == 0 && !active {
                    return None;
                }
                let sel = format!("recomp-source-{src:?}").to_ascii_lowercase();
                Some(
                    tonal_pill_surface(ElementId::Name(sel.clone().into()), active, c.primary, cx)
                        .debug_selector(move || sel.clone())
                        .child(SharedString::new_static(src.label()))
                        .child(count_chip(count, c.fg.opacity(0.08), cx))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.sources.contains(&src) {
                                this.sources.retain(|s| *s != src);
                            } else {
                                this.sources.push(src);
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            })
            .collect();
        if pills.len() < 2 && self.sources.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .child(heading_xs(t("manage.recomps.filters.sources"), cx))
                .children(pills)
                .into_any_element(),
        )
    }
    fn tab(
        &self,
        id: &'static str,
        label: SharedString,
        active: bool,
        cb: impl Fn(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        tonal_pill_surface(id, active, UiColors::of(cx).primary, cx)
            .debug_selector(move || id.to_string())
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                cb(this);
                cx.notify();
            }))
            .into_any_element()
    }
}
impl Render for Filters {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(parent) = self.parent.upgrade() else {
            return div().into_any_element();
        };
        let (soon_count, mut origins) = {
            let page = parent.read(cx);
            (page.soon_groups.len(), page.origin_counts.clone())
        };
        let c = UiColors::of(cx);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let summary = if self.soon {
            Counts::compute(&self.upcoming_facts, false, false, &self.sources)
        } else {
            Counts::compute(
                &self.available_facts,
                self.native,
                self.installable_only,
                &self.sources,
            )
        };
        let source_row = self.source_row(&summary, cx);
        let counts = &summary.by_origin;
        let total = if self.origins.is_empty() {
            summary.all
        } else {
            self.origins.iter().filter_map(|k| counts.get(k)).sum()
        };
        if self.soon {
            origins.retain(|(id, _, _)| counts.contains_key(id) || self.origins.contains(id));
        }
        let tools = self.filter_tools(soon_count, w, cx);
        let mut tabs = h_flex().w_full().flex_wrap().gap_1().child(self.tab(
            "recomp-show-all",
            t("manage.recomps.scope.all"),
            self.category == Category::All,
            |s| s.category = Category::All,
            cx,
        ));
        let mut list = v_flex().w_full().gap_2().pr_2();
        let width = clamped_modal_width(FILTER_WIDTH, w) - w.rem_size() * 3.;
        let cols = if width >= w.rem_size() * 60. {
            4
        } else if width >= w.rem_size() * 45. {
            3
        } else if width >= w.rem_size() * 30. {
            2
        } else {
            1
        };
        let mut found = false;
        for (index, group) in Family::ALL.into_iter().enumerate() {
            let label = group.label();
            if !origins.iter().any(|(id, _, _)| family(id) == group) {
                continue;
            }
            tabs = tabs.child(
                tonal_pill_surface(
                    ("recomp-family", index),
                    self.category == Category::Family(group),
                    c.primary,
                    cx,
                )
                .debug_selector(move || {
                    if group == Family::Pc {
                        "recomp-family-pc".to_owned()
                    } else {
                        format!("recomp-family-{index}")
                    }
                })
                .child(label.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.category = Category::Family(group);
                    cx.notify();
                })),
            );
            let items: Vec<_> = origins
                .iter()
                .filter(|(id, title, _)| {
                    family(id) == group
                        && self.category.includes(id)
                        && format!("{} {} {} {}", label, title, id, logo_id(id))
                            .to_lowercase()
                            .contains(&query)
                })
                .collect();
            if items.is_empty() {
                continue;
            }
            found = true;
            list = list.child(heading_xs(label, cx));
            for chunk in items.chunks(cols) {
                let mut row = h_flex().w_full().gap_2();
                for (id, title, _) in chunk.iter().copied() {
                    let key = id.clone();
                    let sel = format!("recomp-origin-{id}");
                    let active = self.origins.contains(id);
                    let logo = SystemLogo::of(logo_id(id), rems(3.), rems(1.75))
                        .map(IntoElement::into_any_element)
                        .unwrap_or_else(|| {
                            Icon::new(if id == "pc" {
                                IconName::Monitor
                            } else if id == "mobile" {
                                IconName::Smartphone
                            } else {
                                IconName::Layers
                            })
                            .large()
                            .into_any_element()
                        });
                    row = row.child(
                        tonal_pill_surface(
                            ElementId::Name(sel.clone().into()),
                            active,
                            c.primary,
                            cx,
                        )
                        .debug_selector(move || sel.clone())
                        .rounded(rems(0.65))
                        .flex_1()
                        .min_w_0()
                        .h(rems(2.8))
                        .px_2()
                        .child(logo)
                        .child(div().min_w_0().flex_1().truncate().child(title.clone()))
                        .child(count_chip(
                            counts.get(id).copied().unwrap_or_default(),
                            c.fg.opacity(0.08),
                            cx,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.origins.contains(&key) {
                                this.origins.retain(|i| i != &key);
                            } else {
                                this.origins.push(key.clone());
                            }
                            cx.notify();
                        })),
                    );
                }
                for _ in chunk.len()..cols {
                    row = row.child(div().flex_1());
                }
                list = list.child(row);
            }
        }
        if !found {
            list = list.child(t("manage.recomps.filters.no_platforms"));
        }
        tabs = tabs.child(self.tab(
            "recomp-scope-consoles",
            t("manage.recomps.scope.consoles"),
            self.category == Category::Consoles,
            |s| s.category = Category::Consoles,
            cx,
        ));
        let cap = (visible_size(w).height - w.rem_size() * 17.)
            .max(w.rem_size() * 5.)
            .min(w.rem_size() * 34.);
        v_flex()
            .w_full()
            .gap_3()
            .child(tools)
            .children(source_row)
            .child(tabs)
            .child(max_h_scroll("recomp-platform-scroll", cap, list))
            .child(
                row_between()
                    .child(cap_btn(
                        "recomp-reset",
                        CapsuleBtnVariant::Ghost,
                        None,
                        t("manage.recomps.action.clear_filters"),
                        cx.listener(|this, _, w, cx| {
                            this.origins.clear();
                            this.sources.clear();
                            this.native = false;
                            this.installable_only = true;
                            this.soon = false;
                            this.category = Category::All;
                            this.search.update(cx, |s, cx| s.set_value("", w, cx));
                            cx.notify();
                        }),
                    ))
                    .child(CapsuleBtn {
                        debug_id: Some("recomp-apply".into()),
                        ..cap_btn(
                            "recomp-apply",
                            CapsuleBtnVariant::Primary,
                            Some(IconName::Check),
                            t_args(
                                "manage.recomps.filters.apply",
                                &[("count", &total.to_string())],
                            ),
                            cx.listener(|this, _, w, cx| this.apply(w, cx)),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Category, Family};

    #[test]
    fn pc_is_separate_from_other_platforms() {
        assert!(Category::Family(Family::Pc).includes("pc"));
        assert!(!Category::Family(Family::Other).includes("pc"));
        assert!(Category::Family(Family::Other).includes("mobile"));
        assert!(!Category::Family(Family::Pc).includes("mobile"));
    }

    #[test]
    fn consoles_excludes_computers_mobile_and_non_console_sources() {
        for id in ["ps1", "n64", "x360", "dc", "atari2600", "cdi", "pce"] {
            assert!(Category::Consoles.includes(id), "{id}");
        }
        for id in ["pc", "amiga", "mobile", "arcade", "other"] {
            assert!(!Category::Consoles.includes(id), "{id}");
            assert!(Category::All.includes(id));
        }
    }
}
