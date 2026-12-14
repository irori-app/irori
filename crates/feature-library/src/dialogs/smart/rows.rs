//! 1-click rule row rendering for [`super::SmartEditor`]: inline segmented
//! rails, toggle chips (capped cleanly at 6 options with searchable overflow),
//! multi-select tag/genre/system/category pickers, and capsule range inputs.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::Select;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_services::Rule;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::kinds::Kind;
use super::picker::{PickerOption, options_for_rule, render_multi_picker_popover};
use super::{List, Row, SmartEditor};
use crate::dialogs::collection_look::capsule_input;

/// Show all options as inline toggle chips when there are at most this many;
/// larger sets show the top [`INLINE_OVERFLOW_CAP`] plus picked chips and a
/// searchable `+ More` popover.
const MAX_INLINE_OPTIONS: usize = 6;
const INLINE_OVERFLOW_CAP: usize = 4;

impl SmartEditor {
    pub(super) fn render_rows(
        &self,
        list: List,
        has_exo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = match list {
            List::Rules => &self.rules,
            List::LeaveOut => &self.leave_out,
        };
        rows.iter()
            .enumerate()
            .map(|(ix, row)| self.render_row(list, ix, row, has_exo, window, cx))
            .collect()
    }

    fn render_row(
        &self,
        list: List,
        ix: usize,
        row: &Row,
        has_exo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_leave_out = list == List::LeaveOut;
        let prefix = if is_leave_out { "leave-out" } else { "rule" };
        let row_id = row.id;
        let id = |part: &str| SharedString::from(format!("smart-{prefix}-{row_id}-{part}"));
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let row_bg = theme.background.opacity(0.6);

        let move_tip = if is_leave_out {
            t("library.smart.move_to_rules")
        } else {
            t("library.smart.move_to_leave_out")
        };
        let move_btn = Button::new(id("move"))
            .xsmall()
            .ghost()
            .rounded_full()
            .icon(IconName::ArrowDownUp)
            .tooltip(move_tip)
            .on_click(cx.listener(move |this, _, _, cx| this.move_row(list, ix, cx)));

        let remove_btn = Button::new(id("remove"))
            .xsmall()
            .ghost()
            .rounded_full()
            .icon(IconName::X)
            .tooltip(t("library.smart.remove_rule"))
            .on_click(cx.listener(move |this, _, _, cx| this.remove(list, ix, cx)));

        let Some(rule) = &row.rule else {
            return h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .px_2p5()
                .py_1p5()
                .rounded(rems(0.65))
                .bg(row_bg)
                .border_1()
                .border_color(hairline)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t("library.smart.unknown_rule")),
                )
                .child(remove_btn)
                .into_any_element();
        };

        let kind = Kind::of(rule);
        let kind_button = div().w(rems(11.)).flex_none().child(
            Select::new(&row.kind)
                .small()
                .search_placeholder(t("library.smart.find_rule"))
                .menu_width(rems(16.5)),
        );

        let value: AnyElement = if kind.typed() {
            self.render_typed_value(kind, row, has_exo, window, cx)
        } else {
            self.render_choice_value(list, row_id, rule, is_leave_out, cx)
        };

        h_flex()
            .w_full()
            .items_start()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded(rems(0.65))
            .bg(row_bg)
            .border_1()
            .border_color(hairline)
            .child(kind_button)
            .child(div().flex_1().min_w_0().pt_0p5().child(value))
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap_0p5()
                    .child(move_btn)
                    .child(remove_btn),
            )
            .into_any_element()
    }

    fn render_typed_value(
        &self,
        kind: Kind,
        row: &Row,
        has_exo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let ranged = kind.ranged();
        let unit = kind.unit();
        let is_query = kind == Kind::Query;
        let query_hint = if has_exo {
            t("library.search.operators_hint_exo")
        } else {
            t("library.search.operators_hint")
        };

        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(capsule_input(&row.a, None, true, true, window, cx)),
            )
            .when(ranged, |el| {
                el.child(div().text_xs().text_color(muted).child("-"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(capsule_input(&row.b, None, true, true, window, cx)),
                    )
            })
            .when_some(unit, |el, unit| {
                el.child(div().flex_none().text_xs().text_color(muted).child(unit))
            })
            .when(is_query, |el| {
                let row_id = row.id;
                el.child(
                    div()
                        .id(SharedString::from(format!("smart-query-hint-{row_id}")))
                        .flex_none()
                        .p_1()
                        .rounded_full()
                        .text_color(muted)
                        .hover(move |s| s.text_color(fg))
                        .keyboard_focusable(cx)
                        .tooltip(move |w, cx| Tooltip::new(query_hint.clone()).build(w, cx))
                        .child(Icon::new(IconName::Info).xsmall()),
                )
            })
            .into_any_element()
    }

    fn render_choice_value(
        &self,
        list: List,
        row_id: usize,
        rule: &Rule,
        is_leave_out: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let accent = if is_leave_out {
            theme.warning
        } else {
            theme.primary
        };
        let active_fg = legible(accent, &[theme.background], TEXT_CONTRAST, cx);
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let idle_bg = theme.secondary.opacity(0.42);
        let hover_bg = theme.secondary.opacity(0.8);

        match rule {
            Rule::Installed { installed } => {
                let opts = [
                    (true, t("library.smart.installed_yes")),
                    (false, t("library.smart.installed_no")),
                ];
                self.render_binary_rail(
                    list,
                    row_id,
                    opts.into_iter().map(|(v, label)| {
                        (
                            label,
                            *installed == v,
                            Rc::new(move |r: &mut Rule| *r = Rule::Installed { installed: v })
                                as Rc<dyn Fn(&mut Rule)>,
                        )
                    }),
                    accent,
                    active_fg,
                    cx,
                )
            }
            Rule::Controller { full } => {
                let opts = [
                    (false, t("library.controller.any")),
                    (true, t("library.controller.full")),
                ];
                self.render_binary_rail(
                    list,
                    row_id,
                    opts.into_iter().map(|(v, label)| {
                        (
                            label,
                            *full == v,
                            Rc::new(move |r: &mut Rule| *r = Rule::Controller { full: v })
                                as Rc<dyn Fn(&mut Rule)>,
                        )
                    }),
                    accent,
                    active_fg,
                    cx,
                )
            }
            Rule::AgeRating {
                max_age,
                include_unrated,
            } => {
                let unrated = *include_unrated;
                let current_age = *max_age;
                let mut chips: Vec<AnyElement> = crate::filter::AGE_LIMITS
                    .into_iter()
                    .map(|limit| {
                        let selected = current_age == limit;
                        let label =
                            t_args("library.smart.age_up_to", &[("age", &limit.to_string())]);
                        self.toggle_chip(
                            SharedString::from(format!("smart-age-{row_id}-{limit}")),
                            label,
                            None,
                            selected,
                            accent,
                            active_fg,
                            idle_bg,
                            hover_bg,
                            hairline,
                            fg,
                            muted,
                            cx.listener(move |this, _, _, cx| {
                                this.edit_rule_by_id(
                                    list,
                                    row_id,
                                    |r| {
                                        *r = Rule::AgeRating {
                                            max_age: limit,
                                            include_unrated: unrated,
                                        };
                                    },
                                    cx,
                                );
                            }),
                            cx,
                        )
                    })
                    .collect();
                chips.push(self.toggle_chip(
                    SharedString::from(format!("smart-age-unrated-{row_id}")),
                    t("library.smart.age_include_unrated"),
                    None,
                    unrated,
                    accent,
                    active_fg,
                    idle_bg,
                    hover_bg,
                    hairline,
                    fg,
                    muted,
                    cx.listener(move |this, _, _, cx| {
                        this.edit_rule_by_id(
                            list,
                            row_id,
                            |r| {
                                *r = Rule::AgeRating {
                                    max_age: current_age,
                                    include_unrated: !unrated,
                                };
                            },
                            cx,
                        );
                    }),
                    cx,
                ));
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1()
                    .children(chips)
                    .into_any_element()
            }
            Rule::Store { .. }
            | Rule::Status { .. }
            | Rule::AchievementStatus { .. }
            | Rule::Mode { .. }
            | Rule::ExoCollection { .. } => {
                let (snapshot, user) = {
                    let lib = models(cx).library.read(cx);
                    (lib.snapshot.clone(), lib.user.clone())
                };
                let options = options_for_rule(rule, &snapshot, &user);
                self.render_inline_or_overflow_chips(
                    list,
                    row_id,
                    is_leave_out,
                    options,
                    accent,
                    active_fg,
                    cx,
                )
            }
            Rule::Tags { .. }
            | Rule::Genre { .. }
            | Rule::System { .. }
            | Rule::Category { .. } => {
                let (snapshot, user) = {
                    let lib = models(cx).library.read(cx);
                    (lib.snapshot.clone(), lib.user.clone())
                };
                let allow_custom = matches!(rule, Rule::Tags { .. } | Rule::Genre { .. });
                let options = options_for_rule(rule, &snapshot, &user);
                self.render_picked_chips_with_picker(
                    list,
                    row_id,
                    is_leave_out,
                    allow_custom,
                    options,
                    accent,
                    active_fg,
                    cx,
                )
            }
            _ => div()
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(muted)
                .when_some(Kind::of(rule).hint(), |el, hint| el.child(hint))
                .into_any_element(),
        }
    }

    fn render_binary_rail(
        &self,
        list: List,
        row_id: usize,
        items: impl IntoIterator<Item = (SharedString, bool, Rc<dyn Fn(&mut Rule)>)>,
        accent: Hsla,
        active_fg: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let fg = theme.foreground;

        h_flex()
            .p(px(2.))
            .rounded_full()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(hairline)
            .gap_0p5()
            .children(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(ix, (label, active, apply))| {
                        h_flex()
                            .id(SharedString::from(format!("smart-rail-{row_id}-{ix}")))
                            .cursor_pointer()
                            .keyboard_focusable(cx)
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .text_xs()
                            .when(active, |el| {
                                el.bg(accent.opacity(0.18))
                                    .border_1()
                                    .border_color(accent.opacity(0.55))
                                    .text_color(active_fg)
                                    .font_semibold()
                            })
                            .when(!active, |el| {
                                el.text_color(muted).hover(move |s| s.text_color(fg))
                            })
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let apply = Rc::clone(&apply);
                                this.edit_rule_by_id(list, row_id, |r| apply(r), cx);
                            }))
                    }),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inline_or_overflow_chips(
        &self,
        list: List,
        row_id: usize,
        is_leave_out: bool,
        options: Vec<PickerOption>,
        accent: Hsla,
        active_fg: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let idle_bg = theme.secondary.opacity(0.42);
        let hover_bg = theme.secondary.opacity(0.8);

        if options.is_empty() {
            return div()
                .text_xs()
                .text_color(muted)
                .child(t("library.smart.choose"))
                .into_any_element();
        }

        let needs_overflow = options.len() > MAX_INLINE_OPTIONS;
        let mut shown_indices: Vec<usize> = Vec::new();
        if needs_overflow {
            for (ix, opt) in options.iter().enumerate() {
                if opt.selected {
                    shown_indices.push(ix);
                }
            }
            for (ix, opt) in options.iter().enumerate() {
                if shown_indices.len() >= INLINE_OVERFLOW_CAP && !opt.selected {
                    break;
                }
                if !shown_indices.contains(&ix) {
                    shown_indices.push(ix);
                }
            }
        } else {
            shown_indices.extend(0..options.len());
        }

        let mut chips: Vec<AnyElement> = shown_indices
            .into_iter()
            .filter_map(|ix| options.get(ix))
            .map(|opt| {
                let toggle = Rc::clone(&opt.toggle);
                self.toggle_chip(
                    SharedString::from(format!("smart-chip-{row_id}-{}", opt.id)),
                    opt.label.clone(),
                    (opt.count > 0).then_some(opt.count),
                    opt.selected,
                    accent,
                    active_fg,
                    idle_bg,
                    hover_bg,
                    hairline,
                    fg,
                    muted,
                    cx.listener(move |this, _, _, cx| {
                        let toggle = Rc::clone(&toggle);
                        this.edit_rule_by_id(list, row_id, |r| toggle(r), cx);
                    }),
                    cx,
                )
            })
            .collect();

        if needs_overflow {
            let is_open = self.open_picker == Some((list, row_id));
            chips.push(render_multi_picker_popover(
                SharedString::from(format!("smart-overflow-{row_id}")),
                t("library.smart.more_options"),
                list,
                row_id,
                is_open,
                is_leave_out,
                false,
                options,
                self.picker_search.clone(),
                cx,
            ));
        }

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(chips)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_picked_chips_with_picker(
        &self,
        list: List,
        row_id: usize,
        is_leave_out: bool,
        allow_custom: bool,
        options: Vec<PickerOption>,
        accent: Hsla,
        active_fg: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_chips: Vec<AnyElement> = options
            .iter()
            .filter(|o| o.selected)
            .map(|opt| {
                let toggle = Rc::clone(&opt.toggle);
                h_flex()
                    .id(SharedString::from(format!(
                        "smart-picked-{row_id}-{}",
                        opt.id
                    )))
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(accent.opacity(0.16))
                    .border_1()
                    .border_color(accent.opacity(0.55))
                    .text_xs()
                    .font_semibold()
                    .text_color(active_fg)
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .child(div().max_w(rems(10.)).truncate().child(opt.label.clone()))
                    .child(Icon::new(IconName::X).xsmall().flex_shrink_0())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let toggle = Rc::clone(&toggle);
                        this.edit_rule_by_id(list, row_id, |r| toggle(r), cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let trigger_label = if selected_chips.is_empty() {
            t("library.smart.choose")
        } else {
            t("library.smart.more_options")
        };
        let is_open = self.open_picker == Some((list, row_id));
        let picker = render_multi_picker_popover(
            SharedString::from(format!("smart-multi-{row_id}")),
            trigger_label,
            list,
            row_id,
            is_open,
            is_leave_out,
            allow_custom,
            options,
            self.picker_search.clone(),
            cx,
        );

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(selected_chips)
            .child(picker)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn toggle_chip(
        &self,
        id: SharedString,
        label: SharedString,
        count: Option<usize>,
        selected: bool,
        accent: Hsla,
        active_fg: Hsla,
        idle_bg: Hsla,
        hover_bg: Hsla,
        hairline: Hsla,
        fg: Hsla,
        muted: Hsla,
        on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        h_flex()
            .id(id)
            .items_center()
            .gap_1()
            .px_2()
            .py_0p5()
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .text_xs()
            .when(selected, |el| {
                el.bg(accent.opacity(0.16))
                    .border_color(accent.opacity(0.55))
                    .text_color(active_fg)
                    .font_semibold()
            })
            .when(!selected, |el| {
                el.bg(idle_bg)
                    .border_color(hairline)
                    .text_color(muted)
                    .hover(move |s| s.bg(hover_bg).text_color(fg))
            })
            .child(div().max_w(rems(9.)).truncate().child(label))
            .when_some(count, |el, n| {
                el.child(
                    div()
                        .font_family(mono)
                        .text_xs()
                        .opacity(0.65)
                        .child(n.to_string()),
                )
            })
            .on_click(on_click)
            .into_any_element()
    }
}
