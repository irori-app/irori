//! Tactile popover controls for `Stores -> Recomp`:
//! Semantic-icon Sort, and 3-card wireframe Layout.

use gpui_kit::assets::IconName;
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::{h_flex, v_flex};

use gpui_kit::{
    Anchor, AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, WeakEntity, Window, rems,
};
use irori_core::HostPlatform;

use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use crate::common::heading_xs;
use crate::popovers::{
    LayoutPreviewKind, popover_trigger_pill, sort_popover_row, wireframe_layout_card,
};

use super::actions::{ALL_SORTS, layout_label, sort_label};

use super::{PAGE, RecompSort, RecompsSection, ViewMode};

pub(super) fn native_filter_label() -> SharedString {
    match HostPlatform::current() {
        HostPlatform::Linux => t("manage.recomps.filter.linux_only"),
        HostPlatform::Mac => t("manage.recomps.filter.macos_only"),
        HostPlatform::Windows => t("manage.recomps.filter.native_only"),
    }
}

fn sort_icon_and_tone(sort: RecompSort, cx: &App) -> (IconName, Hsla) {
    let c = UiColors::of(cx);
    match sort {
        RecompSort::Popular => (IconName::Flame, c.warning),
        RecompSort::Rating => (IconName::Star, c.primary),
        RecompSort::Downloads => (IconName::Download, c.info),
        RecompSort::Updated => (IconName::Clock, c.success),
        RecompSort::Alpha => (IconName::ArrowDownAZ, c.muted),
    }
}

fn layout_icon(mode: ViewMode) -> IconName {
    match mode {
        ViewMode::Grid => IconName::LayoutGrid,
        ViewMode::Wide => IconName::Rows3,
        ViewMode::List => IconName::List,
    }
}

fn pick_and_dismiss<E>(
    weak: WeakEntity<RecompsSection>,
    popover: WeakEntity<PopoverState>,
    f: impl Fn(&mut RecompsSection, &E, &mut Window, &mut Context<RecompsSection>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    move |ev, w, cx| {
        let _ = weak.update(cx, |this, cx| f(this, ev, w, cx));
        let _ = popover.update(cx, |s, cx| s.dismiss(w, cx));
    }
}

impl RecompsSection {
    /// Semantic-icon `Sort` popover.
    pub(super) fn render_sort_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.sort;
        let trigger = popover_trigger_pill(
            "recomp-sort-trigger",
            IconName::ArrowDownUp,
            Some(sort_label(current)),
            current != RecompSort::Popular,
            cx,
        )
        .debug_selector(|| "recomp-sort-trigger".to_string());

        let weak = cx.entity().downgrade();
        Popover::new("recomp-sort-popover")
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_state, _window, cx| {
                let popover = cx.entity().downgrade();
                v_flex()
                    .w(rems(14.5))
                    .gap_0p5()
                    .children(ALL_SORTS.into_iter().map(|opt| {
                        let (icon, tone) = sort_icon_and_tone(opt, cx);
                        sort_popover_row(
                            ElementId::Name(format!("recomp-sort-{opt:?}").into()),
                            icon,
                            tone,
                            sort_label(opt),
                            current == opt,
                            pick_and_dismiss(weak.clone(), popover.clone(), move |t, _, _, cx| {
                                if t.sort != opt {
                                    t.sort = opt;
                                    t.visible = PAGE;
                                    t.persist_prefs(cx);
                                    cx.notify();
                                }
                            }),
                            cx,
                        )
                    }))
            })
            .into_any_element()
    }

    /// Single `Layout` popover expanding into 3 geometric wireframe miniature cards.
    pub(super) fn render_layout_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.layout;
        let tip = layout_label(current);
        let trigger = popover_trigger_pill(
            "recomp-layout-trigger",
            layout_icon(current),
            None,
            false,
            cx,
        )
        .debug_selector(|| "recomp-layout-trigger".to_string())
        .tooltip(tip.clone())
        .accessibility_label(tip);

        let weak = cx.entity().downgrade();
        Popover::new("recomp-layout-popover")
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_state, _window, cx| {
                let popover = cx.entity().downgrade();
                let modes = [
                    (
                        "recomp-layout-grid",
                        LayoutPreviewKind::Cover,
                        ViewMode::Grid,
                    ),
                    (
                        "recomp-layout-wide",
                        LayoutPreviewKind::Wide,
                        ViewMode::Wide,
                    ),
                    (
                        "recomp-layout-list",
                        LayoutPreviewKind::List,
                        ViewMode::List,
                    ),
                ];
                v_flex()
                    .w(rems(20.5))
                    .gap_2()
                    .child(heading_xs(t("manage.deals.layout_title"), cx))
                    .child(h_flex().w_full().gap_2().children(modes.into_iter().map(
                        |(id, kind, mode)| {
                            wireframe_layout_card(
                                id,
                                kind,
                                layout_label(mode),
                                current == mode,
                                pick_and_dismiss(
                                    weak.clone(),
                                    popover.clone(),
                                    move |t, _, _, cx| {
                                        if t.layout != mode {
                                            t.layout = mode;
                                            t.persist_prefs(cx);
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            )
                        },
                    )))
            })
            .into_any_element()
    }
}
