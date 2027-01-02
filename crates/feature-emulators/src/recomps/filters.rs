//! Draft platform and availability filters. Closing the dialog discards the draft.
use super::cards::render_origin_logo;
use super::popovers::native_filter_label;
use super::query::{FilterState, StoreSnapshot, matching_groups, origin_logo_id};
use super::toolbar::count_chip;
use super::{PAGE, RecompsSection};
use crate::common::{cap_btn, capsule_input, heading_xs, row_between, tonal_pill_surface};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, WeakEntity, Window, div, rems,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, clamped_modal_width, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{max_h_scroll, visible_size};
use irori_ui::theme::UiColors;
use std::rc::Rc;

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

#[derive(Default)]
struct Counts {
    by_origin: std::collections::HashMap<String, usize>,
    all: usize,
}
impl Counts {
    fn add(&mut self, g: &super::DisplayGroup) {
        self.all += 1;
        if let Some(id) = g.primary.origin.as_deref() {
            *self.by_origin.entry(id.to_ascii_lowercase()).or_default() += 1;
        }
    }
}

struct Filters {
    available: Counts,
    compatible: Counts,
    upcoming: Counts,
    parent: WeakEntity<RecompsSection>,
    search: Entity<InputState>,
    _sub: Subscription,
    origins: Vec<String>,
    native: bool,
    soon: bool,
    category: Category,
}
impl RecompsSection {
    pub(super) fn render_filters_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.selected_origins.len()
            + usize::from(self.coming_soon_only)
            + usize::from(self.native_only && !self.coming_soon_only);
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
        // Compute counts once per dialog, not on each search keystroke or hover.
        let snap = StoreSnapshot::capture(cx, &self.detected_copies, &self.favorites);
        let filter = FilterState {
            selected_origins: &[],
            query: &self.query,
            sort: self.sort,
            native_only: false,
        };
        let mut available = Counts::default();
        let mut compatible = Counts::default();
        let mut upcoming = Counts::default();
        for g in matching_groups(&self.groups, &self.origin_names, &filter) {
            if (self.ready_only && !snap.group_has_copy(g))
                || (self.favorites_only && !snap.group_is_favorite(g))
            {
                continue;
            }
            available.add(g);
            if super::is_native_on_host(&g.primary) {
                compatible.add(g);
            }
        }
        for g in matching_groups(&self.soon_groups, &self.origin_names, &filter) {
            if !self.favorites_only || snap.group_is_favorite(g) {
                upcoming.add(g);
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
                available,
                compatible,
                upcoming,
                parent,
                search,
                _sub: sub,
                origins: self.selected_origins.clone(),
                native: self.native_only,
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
                page.coming_soon_only = self.soon;
                if self.soon {
                    page.ready_only = false;
                }
                page.native_only = self.native;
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
    fn render_platform_tile(
        &self,
        id: &str,
        title: &str,
        count: usize,
        c: &UiColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = id.to_owned();
        let sel = format!("recomp-origin-{id}");
        let active = self.origins.contains(&key);
        let logo = render_origin_logo(id, 2.05, 2.45, 11.5, false, 0.32).unwrap_or_else(|| {
            Icon::new(if id == "pc" {
                IconName::Monitor
            } else if id == "mobile" {
                IconName::Smartphone
            } else {
                IconName::Layers
            })
            .size(rems(2.15))
            .into_any_element()
        });
        tonal_pill_surface(ElementId::Name(sel.clone().into()), active, c.primary, cx)
            .debug_selector(move || sel.clone())
            .flex_col()
            .items_stretch()
            .justify_between()
            .rounded(rems(0.75))
            .flex_1()
            .min_w_0()
            .h(rems(5.8))
            .p_2p5()
            .gap_1p5()
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(logo),
            )
            .child(
                row_between()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_xs()
                            .font_medium()
                            .truncate()
                            .child(title.to_owned()),
                    )
                    .child(count_chip(count, c.fg.opacity(0.08), cx)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.origins.contains(&key) {
                    this.origins.retain(|i| i != &key);
                } else {
                    this.origins.push(key.clone());
                }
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
        let page = parent.read(cx);
        let c = UiColors::of(cx);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let soon_count = page.soon_groups.len();
        let summary = if self.soon {
            &self.upcoming
        } else if self.native {
            &self.compatible
        } else {
            &self.available
        };
        let counts = &summary.by_origin;
        let total = if self.origins.is_empty() {
            summary.all
        } else {
            self.origins.iter().filter_map(|k| counts.get(k)).sum()
        };
        let mut origins = page.origin_counts.clone();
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
        let cols = if width >= w.rem_size() * 48. {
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
                        && format!("{} {} {} {}", label, title, id, origin_logo_id(id))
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
                    let count = counts.get(id).copied().unwrap_or_default();
                    row = row.child(self.render_platform_tile(id, title, count, &c, cx));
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
                            this.native = false;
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
    use crate::recomps::query::{is_square_badge_logo, origin_logo_id, origin_logo_suffix};

    #[test]
    fn origin_logo_mapping_handles_aliases_and_xbox_suffixes() {
        assert_eq!(origin_logo_id("gc"), "gamecube");
        assert_eq!(origin_logo_id("PS1"), "psx");
        assert_eq!(origin_logo_id("x360"), "xbox360");
        assert_eq!(origin_logo_id("xseries"), "xbox");
        assert_eq!(origin_logo_id("switch2"), "switch2");
        assert_eq!(origin_logo_suffix("xone"), Some("One"));
        assert_eq!(origin_logo_suffix("xseries"), Some("X|S"));
        assert_eq!(origin_logo_suffix("xbox"), None);
        assert!(is_square_badge_logo("switch"));
        assert!(is_square_badge_logo("switch2"));
        assert!(!is_square_badge_logo("gamecube"));
    }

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
