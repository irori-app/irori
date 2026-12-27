//! 1-click rule row rendering for [`super::SmartEditor`]: inline segmented
//! rails, toggle chips (capped cleanly at 6 options with searchable overflow),
//! multi-select tag/genre/system/category pickers, and capsule range inputs.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::select::Select;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, rems,
};
use irori_services::Rule;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::kinds::Kind;
use super::picker::{PickerOption, options_for_rule};
use super::render::pill_track;
use super::{List, Row, SmartEditor};
use crate::dialogs::collection_look::{capsule_input, removable_pill};
use crate::dialogs::{CapsuleBtnExt as _, icon_btn, muted_xs, track_pill};

/// Show all options as inline toggle chips when there are at most this many;
/// larger sets show the top [`INLINE_OVERFLOW_CAP`] plus picked chips and a
/// searchable `+ More` popover.
const MAX_INLINE_OPTIONS: usize = 6;
const INLINE_OVERFLOW_CAP: usize = 4;

#[derive(Clone, Copy)]
pub(super) struct RowCtx {
    pub(super) list: List,
    pub(super) row_id: usize,
    pub(super) is_leave_out: bool,
    accent: Hsla,
    active_fg: Hsla,
}

fn row_card(cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .rounded(rems(0.65))
        .bg(c.bg.opacity(0.6))
        .border_1()
        .border_color(c.hairline)
}

fn toggle_chip(
    id: SharedString,
    label: SharedString,
    count: Option<usize>,
    selected: bool,
    rctx: RowCtx,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (idle_bg, hover_bg) = (c.secondary.opacity(0.42), c.secondary.opacity(0.8));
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
            el.bg(rctx.accent.opacity(0.16))
                .border_color(rctx.accent.opacity(0.55))
                .text_color(rctx.active_fg)
                .font_semibold()
        })
        .when(!selected, |el| {
            el.bg(idle_bg)
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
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
}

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

        let move_tip = if is_leave_out {
            t("library.smart.move_to_rules")
        } else {
            t("library.smart.move_to_leave_out")
        };
        let editor = cx.entity().downgrade();
        let move_btn = Button::new(id("move"))
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::Ellipsis)
            .dropdown_menu(move |menu, _, _| {
                let editor = editor.clone();
                menu.item(
                    PopupMenuItem::new(move_tip.clone())
                        .icon(IconName::ArrowDownUp)
                        .on_click(move |_, _, cx| {
                            editor
                                .update(cx, |this, cx| this.move_row(list, ix, cx))
                                .ok();
                        }),
                )
            });
        let remove_btn = icon_btn(
            id("remove"),
            IconName::X,
            t("library.smart.remove_rule"),
            cx.listener(move |this, _, _, cx| this.remove(list, ix, cx)),
        )
        .with_size(Size::XSmall);

        let Some(rule) = &row.rule else {
            return row_card(cx)
                .items_center()
                .child(muted_xs(t("library.smart.unknown_rule"), cx).flex_1())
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
        let value = if kind.typed() {
            self.render_typed_value(kind, row, has_exo, window, cx)
        } else {
            self.render_choice_value(list, row_id, rule, is_leave_out, cx)
        };

        if kind.opens_multi_picker() {
            return row_card(cx)
                .items_center()
                .child(kind_button)
                .child(div().flex_1().min_w_0().child(value))
                .child(move_btn)
                .child(remove_btn)
                .into_any_element();
        }
        row_card(cx)
            .flex_col()
            .items_start()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(kind_button)
                    .flex_none()
                    .items_center()
                    .gap_0p5()
                    .child(move_btn)
                    .child(remove_btn),
            )
            .child(div().w_full().min_w_0().child(value))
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
        let c = UiColors::of(cx);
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
            .when(kind.ranged(), |el| {
                el.child(muted_xs("-".into(), cx)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(capsule_input(&row.b, None, true, true, window, cx)),
                )
            })
            .when_some(kind.unit(), |el, unit| {
                el.child(muted_xs(unit, cx).flex_none())
            })
            .when(kind == Kind::Query, |el| {
                let row_id = row.id;
                el.child(
                    div()
                        .id(SharedString::from(format!("smart-query-hint-{row_id}")))
                        .flex_none()
                        .p_1()
                        .rounded_full()
                        .text_color(c.muted)
                        .hover(move |s| s.text_color(c.fg))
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
        let c = UiColors::of(cx);
        let accent = if is_leave_out { c.warning } else { c.primary };
        let rctx = RowCtx {
            list,
            row_id,
            is_leave_out,
            accent,
            active_fg: legible(accent, &[c.bg], TEXT_CONTRAST, cx),
        };

        match rule {
            Rule::Installed { installed } => self.render_bool_rail(
                rctx,
                [
                    (true, t("library.smart.installed_yes")),
                    (false, t("library.smart.installed_no")),
                ],
                *installed,
                |v| Rule::Installed { installed: v },
                cx,
            ),
            Rule::Controller { full } => self.render_bool_rail(
                rctx,
                [
                    (false, t("library.controller.any")),
                    (true, t("library.controller.full")),
                ],
                *full,
                |v| Rule::Controller { full: v },
                cx,
            ),
            Rule::AgeRating {
                max_age,
                include_unrated,
            } => {
                let (current_age, unrated) = (*max_age, *include_unrated);
                let age_chip = |id: String, label, sel, max_age, include_unrated| {
                    toggle_chip(id.into(), label, None, sel, rctx, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_rule_by_id(
                                list,
                                row_id,
                                |r| {
                                    *r = Rule::AgeRating {
                                        max_age,
                                        include_unrated,
                                    };
                                },
                                cx,
                            );
                        }))
                        .into_any_element()
                };
                let chips = crate::filter::AGE_LIMITS
                    .into_iter()
                    .map(|limit| {
                        age_chip(
                            format!("smart-age-{row_id}-{limit}"),
                            t_args("library.smart.age_up_to", &[("age", &limit.to_string())]),
                            current_age == limit,
                            limit,
                            unrated,
                        )
                    })
                    .chain(std::iter::once(age_chip(
                        format!("smart-age-unrated-{row_id}"),
                        t("library.smart.age_include_unrated"),
                        unrated,
                        current_age,
                        !unrated,
                    )));
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1()
                    .children(chips)
                    .into_any_element()
            }
            Rule::Prefix { prefix } => {
                use irori_services_prefixes::PrefixServiceExt as _;
                let idx = irori_ui::backend(cx).cached_library_prefix_index();
                let options = super::picker::prefix_options(prefix, &idx.choices);
                self.render_inline_or_overflow_chips(rctx, options, cx)
            }
            Rule::Store { .. }
            | Rule::Status { .. }
            | Rule::AchievementStatus { .. }
            | Rule::Mode { .. }
            | Rule::ExoCollection { .. }
            | Rule::Tags { .. }
            | Rule::Genre { .. }
            | Rule::System { .. }
            | Rule::Category { .. } => {
                let options = {
                    let lib = models(cx).library.read(cx);
                    options_for_rule(rule, &lib.snapshot, &lib.user)
                };
                if Kind::of(rule).opens_multi_picker() {
                    let allow_custom = matches!(rule, Rule::Tags { .. } | Rule::Genre { .. });
                    self.render_picked_chips_with_picker(rctx, allow_custom, options, cx)
                } else {
                    self.render_inline_or_overflow_chips(rctx, options, cx)
                }
            }
            _ => div()
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(c.muted)
                .when_some(Kind::of(rule).hint(), |el, hint| el.child(hint))
                .into_any_element(),
        }
    }

    fn render_bool_rail(
        &self,
        rctx: RowCtx,
        opts: [(bool, SharedString); 2],
        current: bool,
        make: fn(bool) -> Rule,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        pill_track(cx)
            .children(opts.into_iter().enumerate().map(|(ix, (val, label))| {
                track_pill(
                    SharedString::from(format!("smart-rail-{}-{ix}", rctx.row_id)),
                    current == val,
                    cx,
                )
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_rule_by_id(rctx.list, rctx.row_id, |r| *r = make(val), cx);
                }))
            }))
            .into_any_element()
    }

    fn on_toggle(
        rctx: RowCtx,
        toggle: &Rc<dyn Fn(&mut Rule)>,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let toggle = Rc::clone(toggle);
        cx.listener(move |this, _, _, cx| {
            let toggle = Rc::clone(&toggle);
            this.edit_rule_by_id(rctx.list, rctx.row_id, |r| toggle(r), cx);
        })
    }

    fn render_inline_or_overflow_chips(
        &self,
        rctx: RowCtx,
        options: Vec<PickerOption>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if options.is_empty() {
            return muted_xs(t("library.smart.choose"), cx).into_any_element();
        }
        let needs_overflow = options.len() > MAX_INLINE_OPTIONS;
        let shown: Vec<usize> = if needs_overflow {
            let mut s: Vec<usize> = options
                .iter()
                .enumerate()
                .filter_map(|(i, o)| o.selected.then_some(i))
                .collect();
            for i in 0..options.len() {
                if s.len() >= INLINE_OVERFLOW_CAP {
                    break;
                }
                if !s.contains(&i) {
                    s.push(i);
                }
            }
            s
        } else {
            (0..options.len()).collect()
        };

        let mut chips: Vec<AnyElement> = shown
            .into_iter()
            .filter_map(|ix| options.get(ix))
            .map(|opt| {
                toggle_chip(
                    format!("smart-chip-{}-{}", rctx.row_id, opt.id).into(),
                    opt.label.clone(),
                    (opt.count > 0).then_some(opt.count),
                    opt.selected,
                    rctx,
                    cx,
                )
                .on_click(Self::on_toggle(rctx, &opt.toggle, cx))
                .into_any_element()
            })
            .collect();

        if needs_overflow {
            chips.push(self.render_multi_picker(
                rctx,
                format!("smart-overflow-{}", rctx.row_id).into(),
                t("library.smart.more_options"),
                false,
                options,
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

    fn render_picked_chips_with_picker(
        &self,
        rctx: RowCtx,
        allow_custom: bool,
        options: Vec<PickerOption>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_chips: Vec<AnyElement> = options
            .iter()
            .filter(|o| o.selected)
            .map(|opt| {
                removable_pill(
                    format!("smart-picked-{}-{}", rctx.row_id, opt.id).into(),
                    opt.label.clone(),
                    rctx.accent,
                    rctx.active_fg,
                    cx,
                )
                .on_click(Self::on_toggle(rctx, &opt.toggle, cx))
                .into_any_element()
            })
            .collect();

        let trigger = if selected_chips.is_empty() {
            t("library.smart.choose")
        } else {
            t("library.smart.more_options")
        };
        let picker = self.render_multi_picker(
            rctx,
            format!("smart-multi-{}", rctx.row_id).into(),
            trigger,
            allow_custom,
            options,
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
}
