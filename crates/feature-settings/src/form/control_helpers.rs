//! Choice list, slider serialization, and shared UI widget helpers for the settings form.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, Size, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, rems,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, RowClickFn, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use crate::registry::ChoiceOption;
use crate::widgets::group_panel;

use super::ChoiceItem;
use crate::registry::{FieldKind, FieldSpec, PanelKind};

/// Shared visual configuration for selectable toggle/preset capsule chips across `form/`.
pub(super) struct ChipSpec {
    pub(super) id: SharedString,
    pub(super) debug_id: Option<SharedString>,
    pub(super) label: SharedString,
    pub(super) tooltip: Option<SharedString>,
    pub(super) active: bool,
    pub(super) show_check: bool,
    pub(super) accent_border: bool,
    pub(super) wide_padding: bool,
}

pub(super) fn viewport_rem(window: &Window) -> f32 {
    f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size())
}

pub(super) fn capsule_btn(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    size: Size,
    icon: Option<IconName>,
    label: Option<SharedString>,
    on_click: RowClickFn,
) -> CapsuleBtn {
    let mut btn = CapsuleBtn::new(id.into(), variant);
    btn.size = size;
    btn.icon = icon;
    btn.label = label;
    btn.on_click = Some(on_click);
    btn
}

pub(super) fn reset_icon_btn(
    id: impl Into<ElementId>,
    debug_id: Option<SharedString>,
    on_click: RowClickFn,
) -> AnyElement {
    let mut btn = capsule_btn(
        id,
        CapsuleBtnVariant::Ghost,
        Size::XSmall,
        Some(IconName::RotateCcw),
        None,
        on_click,
    );
    btn.tooltip = Some(t("settings.field.use_default"));
    btn.debug_id = debug_id;
    btn.into_any_element()
}

impl super::SettingsForm {
    pub(super) fn reset_path_btn(&self, path: &'static str, cx: &Context<Self>) -> AnyElement {
        reset_icon_btn(
            ElementId::Name(format!("reset-{path}").into()),
            Some(format!("reset-{path}").into()),
            Box::new(cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx))),
        )
    }

    // Focus the control only on entry. The highlight stays for several seconds
    // and must not pull keyboard users back after they tab away.
    pub(super) fn focus_search_control(
        &self,
        path: &'static str,
        control: Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.prefs_scroll.focus_requested.set(None);
        let focus = cx.focus_handle();
        let previous = window.focused(cx);
        let anchor = focus.clone();
        cx.defer_in(window, move |this, w, cx| {
            if w.focused(cx) != previous || this.highlighted_field != Some(path) {
                return;
            }
            let focused = irori_ui::focus_zones::focus_first_in_container(&anchor, w, cx);
            if focused && path == "panel.web-debrid" {
                // The panel starts with a help icon.
                w.focus_next(cx);
            }
        });
        control.track_focus(&focus)
    }

    pub(super) fn inline_panel_row(
        &self,
        spec: &'static FieldSpec,
        inset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = spec.path;
        let changed = self.is_changed_from_default(spec)
            && matches!(path, "panel.web-debrid" | "panel.achievement-details");
        h_flex()
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .w_full()
            .min_w_0()
            .items_start()
            .px_4()
            .when(inset, |d| d.pb_3())
            .when(!inset, |d| d.py_3())
            .when(changed, |d| {
                d.gap_2()
                    .bg(UiColors::of(cx).primary.opacity(0.06))
                    .child(self.focused_reset_btn(path, window, cx))
            })
            .when(self.highlighted_field == Some(path), |d| {
                d.bg(UiColors::of(cx).primary.opacity(0.14))
            })
            .child(
                gpui_kit::div()
                    .min_w_0()
                    .flex_1()
                    .when(
                        path == "panel.web-debrid"
                            && self.prefs_scroll.focus_requested.get() == Some(path),
                        |d| self.focus_search_control(path, d, window, cx),
                    )
                    .children(self.panels.get(path).cloned()),
            )
            .into_any_element()
    }

    pub(super) fn focused_reset_btn(
        &self,
        path: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = window
            .use_keyed_state(
                ElementId::Name(format!("reset-focus-{path}").into()),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let tip = t("settings.field.use_default");
        let hover = irori_ui::surface::hover_wash(cx);
        h_flex()
            .id(ElementId::Name(format!("reset-{path}").into()))
            .debug_selector(move || format!("reset-{path}"))
            .role(gpui_kit::Role::Button)
            .aria_label(tip.clone())
            .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
            .track_focus(&focus)
            .keyboard_focusable(cx)
            .size(rems(1.5))
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .child(Icon::new(IconName::RotateCcw).xsmall())
            .on_click(cx.listener(move |this, _, window, cx| {
                // Anchor traversal at this row even if the previous click focused
                // another option. The reset disappears on the next frame.
                focus.focus(window, cx);
                // Reload before focusing a text field. Reload intentionally
                // leaves the active editor untouched to protect typing.
                this.reset_field(path, window, cx);
                window.focus_next(cx);
                // The panel heading has a focusable help icon before its options.
                if matches!(path, "panel.web-debrid" | "panel.achievement-details") {
                    window.focus_next(cx);
                }
            }))
            .into_any_element()
    }
}

pub(super) fn divided_card(rows: Vec<AnyElement>, cx: &App) -> Div {
    group_panel(cx).child(divided_stack(rows, cx))
}

pub(super) fn selectable_chip(spec: ChipSpec, on_click: RowClickFn, cx: &App) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let border = irori_ui::surface::hairline_strong(cx);
    let hover = irori_ui::surface::hover_wash(cx);
    h_flex()
        .id(ElementId::Name(spec.id))
        .when_some(spec.debug_id, |d, sel| {
            d.debug_selector(move || sel.to_string())
        })
        .items_center()
        .justify_center()
        .gap_1()
        .when(spec.wide_padding, |d| d.px_3())
        .when(!spec.wide_padding, |d| d.px_2p5())
        .py_1()
        .rounded_full()
        .border_1()
        .text_xs()
        .whitespace_nowrap()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .when(spec.active, |d| {
            d.bg(c.primary.opacity(0.18))
                .border_color(c.primary)
                .text_color(active_fg)
                .font_semibold()
                .when(spec.show_check, |d| {
                    d.child(
                        Icon::new(IconName::Check)
                            .size(rems(0.72))
                            .text_color(active_fg),
                    )
                })
        })
        .when(!spec.active, |d| {
            d.when(!spec.wide_padding, |d| d.bg(c.bg.opacity(0.45)))
                .border_color(if spec.accent_border {
                    c.primary.opacity(0.6)
                } else {
                    border
                })
                .text_color(c.muted)
                .when(spec.wide_padding, |d| d.font_medium())
                .hover(move |s| s.bg(hover).text_color(c.fg))
        })
        .when_some(spec.tooltip, |d, tip| {
            d.tooltip(move |window, cx| irori_ui::tooltip::plain(tip.clone(), window, cx))
        })
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .child(spec.label)
}

/// Select items of a choice field, labelled in the interface language.
pub(super) fn choice_items(options: &[ChoiceOption]) -> Vec<ChoiceItem> {
    options
        .iter()
        .map(|o| ChoiceItem::new(o.value.key(), o.label.text()))
        .collect()
}

/// "Hide nothing", every card a game may hide (never one showing a display:
/// the same rule the launch keeps, `gpu_hide::plan`), and the chosen card
/// even when it can't be hidden now, so the choice stays visible.
pub(super) fn hide_gpu_items(
    adapters: Option<&[irori_services::gpu_hide::Adapter]>,
    current: &str,
) -> Vec<ChoiceItem> {
    use irori_services::gpu_hide::{Plan, plan};
    let mut items = vec![ChoiceItem::new("", t("settings.hide_gpu.none"))];
    let all = adapters.unwrap_or_default();
    items.extend(
        all.iter()
            .filter(|a| matches!(plan(&a.instance_id, all), Plan::Hide(_)))
            .map(|a| ChoiceItem::new(a.instance_id.clone(), a.name.clone())),
    );
    if !current.is_empty() && !items.iter().any(|i| i.key.as_ref() == current) {
        let name = all
            .iter()
            .find(|a| a.instance_id.eq_ignore_ascii_case(current))
            .map_or(current, |a| a.name.as_str());
        let label = if adapters.is_some() {
            t_args("settings.hide_gpu.unavailable", &[("name", name)])
        } else {
            name.to_string().into()
        };
        items.push(ChoiceItem::new(current.to_string(), label));
    }
    items
}

#[cfg(test)]
pub(super) use irori_settings_registry::form_rules::hidden_for_parent_off;
pub(super) use irori_settings_registry::form_rules::{
    game_supports_cloud_saves, hidden_for_game_context, hidden_for_saves_context,
    hidden_for_search_context, hidden_for_wine_kind, slider_json,
};
#[cfg(test)]
use {crate::registry, irori_settings_schema::WineInstallation};

#[cfg(test)]
mod tests;

/// One-shot reveal after layout. A wheel gesture can move away immediately.
#[derive(Default)]
pub(super) struct ColumnScroll {
    pub(super) focus_requested: std::cell::Cell<Option<&'static str>>,
    pub(crate) scroll: gpui_kit::ScrollHandle,
    pub(super) show_heading: bool,
    pub(super) reveal: std::rc::Rc<std::cell::Cell<Option<&'static str>>>,
}

impl ColumnScroll {
    // Reveal a newly opened, moved or searched item after layout. Use only the
    // necessary offset, so a visible row stays put and the wheel remains free.
    pub(super) fn target(&self, name: &'static str, content: impl IntoElement) -> Div {
        let wrapper = gpui_kit::div().w_full().min_w_0().child(content);
        if self.reveal.get() != Some(name) {
            return wrapper;
        }
        let scroll = self.scroll.clone();
        let pending = self.reveal.clone();
        let show_heading = self.show_heading;
        wrapper.on_children_prepainted(move |items, window, _| {
            if pending.get() != Some(name) {
                return;
            }
            pending.set(None);
            let Some(item) = items.first() else { return };
            let frame = scroll.bounds();
            let margin = window.rem_size() * 0.6;
            let top = item.top() - frame.top() - margin;
            let bottom = item.bottom() - frame.bottom() + margin;
            // Search jumps keep the section title visible above a short row.
            let delta = if show_heading
                && (top < gpui_kit::Pixels::ZERO || bottom > gpui_kit::Pixels::ZERO)
            {
                (top - window.rem_size() * 4.).max(bottom.min(top))
            } else if top < gpui_kit::Pixels::ZERO
                || (bottom > gpui_kit::Pixels::ZERO && top < bottom)
            {
                top
            } else {
                bottom.max(gpui_kit::Pixels::ZERO)
            };
            if delta != gpui_kit::Pixels::ZERO {
                let mut offset = scroll.offset();
                offset.y -= delta;
                scroll.set_offset(offset);
                window.refresh();
            }
        })
    }
}

pub(super) fn is_attached_inset(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Panel(
            PanelKind::Igdb
                | PanelKind::LaunchBox
                | PanelKind::ArtworkBacklog
                | PanelKind::Sunshine
                | PanelKind::ScreenScraper
        )
    )
}
