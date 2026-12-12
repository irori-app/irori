//! Less-is-More layout rendering for [`super::SmartEditor`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_services::Match;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::kinds::Kind;
use super::{List, SmartEditor};
use crate::dialogs::categories::NameError;
use crate::dialogs::collection_look::{capsule_input, render_colour_picker, render_icon_picker};

impl SmartEditor {
    fn render_colour_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        render_colour_picker(
            self.colour.as_deref(),
            self.color_popover_open,
            self.color_wheel.clone(),
            |this, _, cx| this.set_colour(None, cx),
            |this, c, _, cx| this.set_colour(Some(c.to_owned()), cx),
            |this, open, window, cx| this.on_colour_popover_toggle(open, window, cx),
            cx,
        )
    }

    fn render_icon_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        render_icon_picker(
            self.colour.as_deref(),
            self.icon.as_deref(),
            self.icon_popover_open,
            self.icon_popover.clone(),
            |this, slug, _, cx| this.set_icon(slug, cx),
            |this, open, window, cx| this.on_icon_popover_toggle(open, window, cx),
            cx,
        )
    }

    /// Fixed bottom add-rule bar: 3 concise 1-click shortcuts + 1 conditional
    /// emulation/eXo shortcut + searchable "More rules" selector.
    fn render_add_bar(
        &self,
        list: List,
        has_systems: bool,
        has_exo: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let idle_bg = theme.secondary.opacity(0.45);
        let hover_bg = theme.secondary.opacity(0.8);

        let mut quick: Vec<(Kind, &'static str)> = match list {
            List::Rules => {
                let mut v = vec![
                    (Kind::Tags, "library.smart.quick.tag"),
                    (Kind::Store, "library.smart.quick.store"),
                    (Kind::Status, "library.smart.quick.status"),
                ];
                if has_exo {
                    v.push((Kind::ExoCollection, "library.smart.quick.exo"));
                } else if has_systems {
                    v.push((Kind::System, "library.smart.quick.system"));
                }
                v
            }
            List::LeaveOut => {
                let mut v = vec![
                    (Kind::Tags, "library.smart.quick.tag"),
                    (Kind::Category, "library.smart.quick.category"),
                ];
                if has_exo {
                    v.push((Kind::ExoCollection, "library.smart.quick.exo"));
                }
                v
            }
        };

        let prefix = match list {
            List::Rules => "rules",
            List::LeaveOut => "leave-out",
        };
        let state = match list {
            List::Rules => &self.add_rule,
            List::LeaveOut => &self.add_leave_out,
        };

        let pills = quick.drain(..).map(|(kind, label_key)| {
            h_flex()
                .id(SharedString::from(format!("smart-quick-{prefix}-{kind:?}")))
                .items_center()
                .gap_1()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(idle_bg)
                .border_1()
                .border_color(hairline)
                .text_xs()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .cursor_pointer()
                .keyboard_focusable(cx)
                .child(Icon::new(IconName::Plus).xsmall())
                .child(t(label_key))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add(list, kind, window, cx);
                }))
        });

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(pills)
            .child(
                div().w(rems(11.)).child(
                    Select::new(state)
                        .small()
                        .icon(IconName::Plus)
                        .placeholder(t("library.smart.more_rules"))
                        .search_placeholder(t("library.smart.find_rule"))
                        .menu_width(rems(17.)),
                ),
            )
            .into_any_element()
    }
}

impl Render for SmartEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = self.draft(cx);
        let (count, samples) = self.preview_matches(&draft, cx);
        let (missing, has_systems, has_exo) = {
            let lib = models(cx).library.read(cx);
            let missing = draft.missing_categories(&lib.user);
            let has_systems = lib.snapshot.games.iter().any(|g| g.system.is_some());
            let has_exo = lib
                .snapshot
                .games
                .iter()
                .any(|g| g.exo_collection.is_some());
            (missing, has_systems, has_exo)
        };

        let rules = self.render_rows(List::Rules, has_exo, window, cx);
        let leave_out = self.render_rows(List::LeaveOut, has_exo, window, cx);
        let has_rules = !rules.is_empty();
        let show_match_mode = self.rules.len() >= 2 || matches!(self.matching, Match::Unknown(_));
        let unknown_mode = matches!(self.matching, Match::Unknown(_));
        let name = self.name_result(cx);

        let (primary, warning, danger, secondary, background, popover, fg, muted, mono) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.warning,
                theme.danger,
                theme.secondary,
                theme.background,
                theme.popover,
                theme.foreground,
                theme.muted_foreground,
                theme.mono_font_family.clone(),
            )
        };
        let hairline = irori_ui::surface::hairline_color(cx);
        let surface_bg = secondary.opacity(0.24);
        let leave_out_bg = secondary.opacity(0.18);
        let primary_ink = legible(primary, &[popover], TEXT_CONTRAST, cx);

        let preview_glyph =
            irori_ui::categories::icon_by_name(self.icon.as_deref(), IconName::Sparkles);
        let preview_tint =
            irori_ui::categories::colour(self.colour.as_deref(), cx).unwrap_or(primary_ink);
        let look_tip = t("library.smart.look_tooltip");
        let look_trigger = h_flex()
            .id("smart-look-toggle")
            .debug_selector(|| "smart-look-toggle".into())
            .items_center()
            .justify_center()
            .size(rems(1.45))
            .rounded_full()
            .bg(preview_tint.opacity(0.16))
            .border_1()
            .border_color(if self.look_open {
                preview_tint.opacity(0.65)
            } else {
                preview_tint.opacity(0.3)
            })
            .cursor_pointer()
            .keyboard_focusable(cx)
            .tooltip(move |w, cx| Tooltip::new(look_tip.clone()).build(w, cx))
            .child(Icon::new(preview_glyph).xsmall().text_color(preview_tint))
            .on_click(cx.listener(|this, _, _, cx| {
                this.look_open = !this.look_open;
                cx.notify();
            }))
            .into_any_element();

        let modes = [
            (Match::All, "library.smart.match_all"),
            (Match::Any, "library.smart.match_any"),
        ];

        let count_label = match count {
            0 => t("library.collection.zero_games"),
            1 => t("library.smart.matches_one"),
            n => t_args("library.smart.matches_other", &[("count", &n.to_string())]),
        };

        let count_pill = h_flex()
            .id("smart-count-preview-toggle")
            .debug_selector(|| "smart-count-preview-toggle".into())
            .items_center()
            .gap_1()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .font_family(mono)
            .text_xs()
            .font_semibold()
            .border_1()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .when_else(
                count > 0,
                |el| {
                    el.bg(primary.opacity(0.14))
                        .border_color(primary.opacity(0.4))
                        .text_color(primary_ink)
                },
                |el| {
                    el.bg(secondary.opacity(0.45))
                        .border_color(hairline)
                        .text_color(muted)
                },
            )
            .child(count_label)
            .child(
                Icon::new(if self.preview_open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .xsmall(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.preview_open = !this.preview_open;
                cx.notify();
            }));

        let look_tray = self.look_open.then(|| {
            v_flex()
                .w_full()
                .gap_2p5()
                .px_3()
                .py_2p5()
                .rounded(rems(0.75))
                .bg(surface_bg)
                .border_1()
                .border_color(hairline)
                .child(self.render_colour_picker(cx))
                .child(self.render_icon_picker(cx))
        });

        let include_block = v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(rems(0.75))
            .bg(surface_bg)
            .border_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(fg)
                            .child(t("library.smart.include_heading")),
                    )
                    .when(show_match_mode, |el| {
                        el.child(
                            h_flex()
                                .p(px(2.))
                                .rounded_full()
                                .bg(secondary.opacity(0.45))
                                .border_1()
                                .border_color(hairline)
                                .gap_0p5()
                                .children(modes.iter().enumerate().map(|(ix, (m, key))| {
                                    let active = self.matching == *m;
                                    let m = m.clone();
                                    div()
                                        .id(("smart-match", ix))
                                        .cursor_pointer()
                                        .keyboard_focusable(cx)
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .text_xs()
                                        .font_medium()
                                        .when(active, |el| {
                                            el.bg(primary.opacity(0.16))
                                                .border_1()
                                                .border_color(primary.opacity(0.55))
                                                .text_color(primary_ink)
                                        })
                                        .when(!active, |el| {
                                            el.text_color(muted).hover(move |s| s.text_color(fg))
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.matching = m.clone();
                                            cx.notify();
                                        }))
                                        .child(t(key))
                                })),
                        )
                    }),
            )
            .when(unknown_mode, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("library.smart.unknown_match")),
                )
            })
            .when(!has_rules, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("library.smart.all_games")),
                )
            })
            .when(has_rules, |el| {
                el.child(
                    v_flex().w_full().max_h(rems(13.)).child(
                        v_flex().flex_1().overflow_hidden().child(
                            div().flex_1().overflow_hidden().child(
                                v_flex()
                                    .id("smart-rules")
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .pr_1p5()
                                    .gap_1p5()
                                    .children(rules),
                            ),
                        ),
                    ),
                )
            })
            .child(self.render_add_bar(List::Rules, has_systems, has_exo, cx));

        let has_leave_out = !leave_out.is_empty();
        let leave_out_block = v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded(rems(0.75))
            .bg(leave_out_bg)
            .border_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .child(Icon::new(IconName::Ban).xsmall().flex_shrink_0())
                    .child(t("library.smart.leave_out")),
            )
            .when(has_leave_out, |el| {
                el.child(
                    v_flex().w_full().max_h(rems(9.5)).child(
                        v_flex().flex_1().overflow_hidden().child(
                            div().flex_1().overflow_hidden().child(
                                v_flex()
                                    .id("smart-leave-out")
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .pr_1p5()
                                    .gap_1p5()
                                    .children(leave_out),
                            ),
                        ),
                    ),
                )
            })
            .child(self.render_add_bar(List::LeaveOut, has_systems, has_exo, cx));

        let preview_drawer = self.preview_open.then(|| {
            v_flex()
                .w_full()
                .gap_1p5()
                .p_2p5()
                .rounded(rems(0.75))
                .bg(surface_bg)
                .border_1()
                .border_color(hairline)
                .child(
                    v_flex().w_full().max_h(rems(8.)).child(
                        v_flex().flex_1().overflow_hidden().child(
                            div().flex_1().overflow_hidden().child(
                                v_flex()
                                    .id("smart-preview-scroll")
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .pr_1p5()
                                    .gap_1()
                                    .when(samples.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(t("library.collection.zero_games")),
                                        )
                                    })
                                    .children(samples.iter().map(|(title, source)| {
                                        h_flex()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(rems(0.45))
                                            .bg(background.opacity(0.55))
                                            .text_xs()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(fg)
                                                    .child(title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_color(muted)
                                                    .child(source.clone()),
                                            )
                                    })),
                            ),
                        ),
                    ),
                )
        });

        v_flex()
            .id("smart-editor-dialog")
            .debug_selector(|| "smart-editor-dialog".into())
            .w_full()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(capsule_input(
                        &self.name,
                        Some(look_trigger),
                        false,
                        false,
                        window,
                        cx,
                    ))
                    .when(name == Err(NameError::Exists), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(danger)
                                .child(NameError::Exists.message()),
                        )
                    }),
            )
            .children(look_tray)
            .child(include_block)
            .child(leave_out_block)
            .when(!missing.is_empty(), |el| {
                el.child(div().text_xs().text_color(warning).child(t_args(
                    "library.smart.missing_categories",
                    &[("names", &missing.join(&t("library.filter.list_separator")))],
                )))
            })
            .children(preview_drawer)
            .child(
                h_flex()
                    .w_full()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(count_pill)
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("smart-cancel")
                                    .outline()
                                    .rounded_full()
                                    .label(t("library.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("smart-save")
                                    .primary()
                                    .rounded_full()
                                    .icon(IconName::Check)
                                    .label(t("library.smart.save"))
                                    .disabled(name.is_err())
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}
