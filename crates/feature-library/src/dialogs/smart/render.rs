//! Less-is-More layout rendering for [`super::SmartEditor`].

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rems,
};
use irori_services::Match;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::kinds::Kind;
use super::{List, SmartEditor};
use crate::dialogs::categories::NameError;
use crate::dialogs::collection::match_count_label;
use crate::dialogs::collection_look::{capsule_input, tonal_panel};
use crate::dialogs::{
    CapsuleBtnExt as _, error_xs, footer_bar, muted_xs, outline_btn, primary_btn, track_pill,
};

pub(super) fn pill_track(cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .p(px(2.))
        .rounded_full()
        .bg(c.secondary.opacity(0.45))
        .border_1()
        .border_color(c.hairline)
        .gap_0p5()
}

pub(super) fn scroll_section(
    id: impl Into<ElementId>,
    max_h: Rems,
    gap: Rems,
    children: Vec<AnyElement>,
) -> Div {
    let inner = v_flex()
        .id(id.into())
        .size_full()
        .overflow_y_scrollbar()
        .pr_1p5()
        .gap(gap)
        .children(children);
    v_flex().w_full().max_h(max_h).child(
        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(div().flex_1().overflow_hidden().child(inner)),
    )
}

impl SmartEditor {
    /// Fixed bottom add-rule bar: 3 concise 1-click shortcuts + 1 conditional
    /// emulation/eXo shortcut + searchable "More rules" selector.
    fn render_add_bar(
        &self,
        list: List,
        has_systems: bool,
        has_exo: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut quick = match list {
            List::Rules => vec![
                (Kind::Tags, t("library.smart.quick.tag")),
                (Kind::Store, t("library.smart.quick.store")),
                (Kind::Status, t("library.smart.quick.status")),
            ],
            List::LeaveOut => vec![
                (Kind::Tags, t("library.smart.quick.tag")),
                (Kind::Category, t("library.smart.quick.category")),
            ],
        };
        if has_exo {
            quick.push((Kind::ExoCollection, t("library.smart.quick.exo")));
        } else if list == List::Rules && has_systems {
            quick.push((Kind::System, t("library.smart.quick.system")));
        }

        let (prefix, state) = match list {
            List::Rules => ("rules", &self.add_rule),
            List::LeaveOut => ("leave-out", &self.add_leave_out),
        };

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(quick.into_iter().map(|(kind, label)| {
                outline_btn(
                    SharedString::from(format!("smart-quick-{prefix}-{kind:?}")),
                    label,
                    cx.listener(move |this, _, w, cx| this.add(list, kind, w, cx)),
                )
                .with_size(Size::XSmall)
                .with_icon(IconName::Plus)
            }))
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
            (
                draft.missing_categories(&lib.user),
                lib.snapshot.games.iter().any(|g| g.system.is_some()),
                lib.snapshot
                    .games
                    .iter()
                    .any(|g| g.exo_collection.is_some()),
            )
        };

        let rules = self.render_rows(List::Rules, has_exo, window, cx);
        let leave_out = self.render_rows(List::LeaveOut, has_exo, window, cx);
        let has_rules = !rules.is_empty();
        let show_match_mode = self.rules.len() >= 2 || matches!(self.matching, Match::Unknown(_));
        let name = self.name_result(cx);

        let c = UiColors::of(cx);
        let (popover, mono) = {
            let theme = cx.theme();
            (theme.popover, theme.mono_font_family.clone())
        };
        let primary_ink = legible(c.primary, &[popover], TEXT_CONTRAST, cx);

        let preview_glyph =
            irori_ui::categories::icon_by_name(self.look.icon.as_deref(), IconName::Sparkles);
        let preview_tint =
            irori_ui::categories::colour(self.look.colour.as_deref(), cx).unwrap_or(primary_ink);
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
            .border_color(preview_tint.opacity(if self.look_open { 0.65 } else { 0.3 }))
            .cursor_pointer()
            .keyboard_focusable(cx)
            .tooltip(move |w, cx| Tooltip::new(look_tip.clone()).build(w, cx))
            .child(Icon::new(preview_glyph).xsmall().text_color(preview_tint))
            .on_click(cx.listener(|this, _, _, cx| {
                this.look_open = !this.look_open;
                cx.notify();
            }))
            .into_any_element();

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
                    el.bg(c.primary.opacity(0.14))
                        .border_color(c.primary.opacity(0.4))
                        .text_color(primary_ink)
                },
                |el| {
                    el.bg(c.secondary.opacity(0.45))
                        .border_color(c.hairline)
                        .text_color(c.muted)
                },
            )
            .child(match_count_label(count))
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

        let look_tray = self.look_open.then(|| self.render_look_tray(cx));

        let modes = [
            (Match::All, t("library.smart.match_all")),
            (Match::Any, t("library.smart.match_any")),
        ];
        let include_block = tonal_panel(0.24, cx)
            .gap_2()
            .p_3()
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
                            .text_color(c.fg)
                            .child(t("library.smart.include_heading")),
                    )
                    .when(show_match_mode, |el| {
                        el.child(pill_track(cx).children(modes.into_iter().enumerate().map(
                            |(ix, (m, label))| {
                                track_pill(("smart-match", ix), self.matching == m, cx)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.matching = m.clone();
                                        cx.notify();
                                    }))
                                    .child(label)
                            },
                        )))
                    }),
            )
            .when(matches!(self.matching, Match::Unknown(_)), |el| {
                el.child(muted_xs(t("library.smart.unknown_match"), cx))
            })
            .when(!has_rules, |el| {
                el.child(muted_xs(t("library.smart.all_games"), cx))
            })
            .when(has_rules, |el| {
                el.child(scroll_section("smart-rules", rems(13.), rems(0.375), rules))
            })
            .child(self.render_add_bar(List::Rules, has_systems, has_exo, cx));

        let leave_out_block = tonal_panel(0.18, cx)
            .gap_2()
            .p_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.muted)
                    .child(Icon::new(IconName::Ban).xsmall().flex_shrink_0())
                    .child(t("library.smart.leave_out")),
            )
            .when(!leave_out.is_empty(), |el| {
                el.child(scroll_section(
                    "smart-leave-out",
                    rems(9.5),
                    rems(0.375),
                    leave_out,
                ))
            })
            .child(self.render_add_bar(List::LeaveOut, has_systems, has_exo, cx));

        let preview_drawer = self.preview_open.then(|| {
            let preview_rows: Vec<AnyElement> = if samples.is_empty() {
                vec![muted_xs(t("library.collection.zero_games"), cx).into_any_element()]
            } else {
                samples
                    .into_iter()
                    .map(|(title, source)| {
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_2()
                            .py_0p5()
                            .rounded(rems(0.45))
                            .bg(c.bg.opacity(0.55))
                            .text_xs()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(c.fg)
                                    .child(title),
                            )
                            .child(div().flex_none().text_color(c.muted).child(source))
                            .into_any_element()
                    })
                    .collect()
            };
            tonal_panel(0.24, cx)
                .gap_1p5()
                .p_2p5()
                .child(scroll_section(
                    "smart-preview-scroll",
                    rems(8.),
                    rems(0.25),
                    preview_rows,
                ))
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
                        el.child(error_xs(NameError::Exists.message(), cx))
                    }),
            )
            .children(look_tray)
            .child(include_block)
            .child(leave_out_block)
            .when(!missing.is_empty(), |el| {
                el.child(div().text_xs().text_color(c.warning).child(t_args(
                    "library.smart.missing_categories",
                    &[("names", &missing.join(&t("library.filter.list_separator")))],
                )))
            })
            .children(preview_drawer)
            .child(
                footer_bar(
                    Some(count_pill.into_any_element()),
                    vec![
                        outline_btn("smart-cancel", t("library.common.cancel"), |_, w, cx| {
                            w.close_dialog(cx)
                        })
                        .with_size(Size::Medium)
                        .into_any_element(),
                        primary_btn(
                            "smart-save",
                            t("library.smart.save"),
                            cx.listener(|this, _, w, cx| this.save(w, cx)),
                        )
                        .with_size(Size::Medium)
                        .with_icon(IconName::Check)
                        .with_disabled(name.is_err())
                        .into_any_element(),
                    ],
                    cx,
                )
                .w_full()
                .items_center(),
            )
    }
}

impl SmartEditor {
    fn render_look_tray(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        tonal_panel(0.24, cx)
            .gap_2p5()
            .px_3()
            .py_2p5()
            .child(self.look.render_colour(|this| &mut this.look, cx))
            .child(self.look.render_icon(|this| &mut this.look, None, cx))
            .child(self.render_music_section(cx))
    }

    fn render_music_section(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        use crate::dialogs::media_picker::{
            MediaKind, MusicCapsuleSpec, first_music_drop, pick_media_file, pick_music_folder,
            remember_dir, render_music_capsule,
        };
        v_flex()
            .w_full()
            .gap_1()
            .child(muted_xs(t("library.media.collection_music"), cx))
            .child(
                render_music_capsule(
                    MusicCapsuleSpec {
                        id_prefix: "smart-music",
                        path: self.music.as_deref(),
                        track_count: None,
                        missing: false,
                    },
                    cx.listener(|_, _, w, cx| {
                        let fut =
                            pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
                        cx.spawn_in(w, async move |this, cx| {
                            if let Some(p) = fut.await {
                                this.update_in(cx, |this, _, cx| {
                                    remember_dir(MediaKind::Audio, &p, false, cx);
                                    this.music = Some(p.to_string_lossy().into_owned());
                                    cx.notify();
                                })
                                .ok();
                            }
                        })
                        .detach();
                    }),
                    cx.listener(|_, _, w, cx| {
                        let fut = pick_music_folder(t("library.media.pick_folder"), cx);
                        cx.spawn_in(w, async move |this, cx| {
                            if let Some(p) = fut.await {
                                this.update_in(cx, |this, _, cx| {
                                    remember_dir(MediaKind::Audio, &p, true, cx);
                                    this.music = Some(p.to_string_lossy().into_owned());
                                    cx.notify();
                                })
                                .ok();
                            }
                        })
                        .detach();
                    }),
                    cx.listener(|this, _, _, cx| {
                        irori_ui::ambient_media::stop_audition(cx);
                        this.music = None;
                        cx.notify();
                    }),
                    cx,
                )
                .on_drop(cx.listener(
                    |this, paths: &gpui_kit::ExternalPaths, _, cx| {
                        if let Some((p, is_dir)) = first_music_drop(paths.paths()) {
                            remember_dir(MediaKind::Audio, &p, is_dir, cx);
                            this.music = Some(p.to_string_lossy().into_owned());
                            cx.notify();
                        }
                    },
                )),
            )
    }
}
