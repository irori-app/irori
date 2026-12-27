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
use crate::dialogs::collection::{GamesEditor, match_count_label};
use crate::dialogs::collection_look::tonal_panel;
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
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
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
        let count = self.pane.ensure_preview(&draft, cx);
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
        let popover = cx.theme().popover;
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
            .size(rems(2.65))
            .rounded_full()
            .bg(preview_tint.opacity(0.16))
            .border_1()
            .border_color(preview_tint.opacity(if self.look_open { 0.65 } else { 0.3 }))
            .cursor_pointer()
            .keyboard_focusable(cx)
            .tooltip(move |w, cx| Tooltip::new(look_tip.clone()).build(w, cx))
            .child(Icon::new(preview_glyph).text_color(preview_tint))
            .on_click(cx.listener(|this, _, _, cx| {
                this.look_open = !this.look_open;
                cx.notify();
            }))
            .into_any_element();

        let count_pill = self.preview_count(&draft, count, cx);

        let look_tray = self.look_open.then(|| self.render_look_tray(cx));

        let modes = [
            (Match::All, t("library.smart.match_all")),
            (Match::Any, t("library.smart.match_any")),
        ];
        let include_block = tonal_panel(0.24, cx)
            .border_color(c.success.opacity(0.32))
            .gap_2()
            .p_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.fg)
                            .child(
                                Icon::new(IconName::Plus)
                                    .xsmall()
                                    .text_color(c.success)
                                    .mr_1(),
                            )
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
            .when(!has_rules && !draft.manual_only, |el| {
                el.child(muted_xs(t("library.smart.all_games"), cx))
            })
            .when(has_rules, |el| {
                el.child(scroll_section("smart-rules", rems(13.), rems(0.375), rules))
            })
            .child(self.render_add_bar(List::Rules, has_systems, has_exo, cx));

        let leave_out_block = self.exclusions(leave_out, has_systems, has_exo, cx);
        v_flex()
            .id("smart-editor-dialog")
            .debug_selector(|| "smart-editor-dialog".into())
            .w_full()
            .gap_3()
            .child(irori_ui::style::max_h_scroll(
                "smart-body",
                (irori_ui::style::visible_size(window).height - window.rem_size() * 9.)
                    .max(window.rem_size() * 9.),
                div().w_full().child(
                    v_flex()
                        .w_full()
                        .gap_3()
                        .child(
                            v_flex()
                                .gap_1()
                                .child(self.pane.banner.render(
                                    &self.name,
                                    look_trigger,
                                    preview_tint,
                                    window,
                                    cx,
                                ))
                                .when(name == Err(NameError::Exists), |el| {
                                    el.child(error_xs(NameError::Exists.message(), cx))
                                }),
                        )
                        .children(look_tray)
                        .child(
                            h_flex()
                                .items_start()
                                .w_full()
                                .gap_3()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_2p5()
                                        .child(include_block)
                                        .child(leave_out_block),
                                )
                                .when(self.preview_open, |el| {
                                    el.child(self.render_games_column(&draft, window, cx))
                                }),
                        )
                        .when(!missing.is_empty(), |el| {
                            el.child(div().text_xs().text_color(c.warning).child(t_args(
                                "library.smart.missing_categories",
                                &[("names", &missing.join(&t("library.filter.list_separator")))],
                            )))
                        }),
                ),
            ))
            .child(
                footer_bar(
                    Some(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div().debug_selector(|| "smart-back".into()).child(
                                    outline_btn(
                                        "smart-back",
                                        t("library.lutris.back"),
                                        cx.listener(|this, _, w, cx| {
                                            let draft = this.draft(cx);
                                            w.close_dialog(cx);
                                            crate::dialogs::collection::open_collection_draft(
                                                this.id.clone(),
                                                draft,
                                                vec![],
                                                w,
                                                cx,
                                            )
                                        }),
                                    )
                                    .with_icon(IconName::ArrowLeft)
                                    .with_size(Size::Small),
                                ),
                            )
                            .child(count_pill)
                            .when(has_rules || !self.leave_out.is_empty(), |el| {
                                el.child(
                                    outline_btn(
                                        "smart-clear",
                                        t("library.toolbar.clear_filters"),
                                        cx.listener(|this, _, _, cx| {
                                            this.clear_conditions(cx);
                                        }),
                                    )
                                    .with_size(Size::Small),
                                )
                            })
                            .into_any_element(),
                    ),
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
        crate::dialogs::collection_look::appearance(
            self.look.render_colour(|this| &mut this.look, cx),
            self.look.render_icon(|this| &mut this.look, None, cx),
            self.render_music_section(cx),
            gpui_kit::component::switch::Switch::new("smart-pin")
                .small()
                .label(t("library.categories.pin"))
                .checked(self.base.look.pinned)
                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                    this.base.look.pinned = *checked;
                    cx.notify();
                })),
            cx,
        )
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

impl SmartEditor {
    fn clear_conditions(&mut self, cx: &mut Context<Self>) {
        self.rules.clear();
        self.leave_out.clear();
        self.open_picker = None;
        self.matching = Match::All;
        cx.notify();
    }
    fn exclusions(
        &self,
        leave_out: Vec<AnyElement>,
        has_systems: bool,
        has_exo: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        if leave_out.is_empty() {
            return div().w_full().child(
                Select::new(&self.add_leave_out)
                    .small()
                    .icon(IconName::Plus)
                    .placeholder(t("library.smart.leave_out"))
                    .search_placeholder(t("library.smart.find_rule"))
                    .menu_width(rems(17.)),
            );
        }
        tonal_panel(0.18, cx)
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
                    .child(
                        Icon::new(IconName::Ban)
                            .xsmall()
                            .text_color(c.danger)
                            .flex_shrink_0(),
                    )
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
            .child(self.render_add_bar(List::LeaveOut, has_systems, has_exo, cx))
    }
}

/// Resolve human-readable values on demand. Counting every tag and genre in
/// a large library on each keystroke would slow down the editor.
fn rules_summary(draft: &irori_services::SmartCategory, cx: &App) -> String {
    use irori_services::{Condition, Rule};
    let lib = models(cx).library.read(cx);
    let describe = |conditions: &[Condition]| {
        conditions
            .iter()
            .filter_map(|condition| {
                let rule = condition.rule.as_ref()?;
                let kind = Kind::of(rule);
                let name = kind.label();
                let values = match rule {
                    Rule::Installed { installed } => {
                        return Some(
                            if *installed {
                                t("library.smart.installed_yes")
                            } else {
                                t("library.smart.installed_no")
                            }
                            .to_string(),
                        );
                    }
                    Rule::Controller { full } => if *full {
                        t("library.controller.full")
                    } else {
                        t("library.controller.any")
                    }
                    .to_string(),
                    Rule::AgeRating {
                        max_age,
                        include_unrated,
                    } => {
                        let mut age =
                            t_args("library.smart.age_up_to", &[("age", &max_age.to_string())])
                                .to_string();
                        if *include_unrated {
                            age.push_str(", ");
                            age.push_str(&t("library.smart.age_include_unrated"));
                        }
                        age
                    }
                    _ if kind.opens_multi_picker() => {
                        super::picker::options_for_rule(rule, &lib.snapshot, &lib.user)
                            .into_iter()
                            .filter(|opt| opt.selected)
                            .map(|o| o.label.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                    _ => {
                        let (a, b) = super::kinds::texts_of(rule);
                        if kind.ranged() {
                            let range = match (a.is_empty(), b.is_empty()) {
                                (true, true) => return Some(name.to_string()),
                                (true, false) => format!("≤ {b}"),
                                (false, true) => format!("≥ {a}"),
                                _ => format!("{a}–{b}"),
                            };
                            kind.unit()
                                .map_or_else(|| range.clone(), |u| format!("{range} {u}"))
                        } else {
                            a
                        }
                    }
                };
                Some(if values.is_empty() {
                    name.to_string()
                } else {
                    format!("{name} · {values}")
                })
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let title = match draft.matching {
        Match::All => t("library.smart.match_all"),
        Match::Any => t("library.smart.match_any"),
        _ => t("library.smart.include_heading"),
    };
    let mut summary = if draft.rules.is_empty() && !draft.manual_only {
        t("library.smart.all_games").to_string()
    } else {
        format!("{title}\n{}", describe(&draft.rules))
    };
    if !draft.leave_out.is_empty() {
        summary.push_str(&format!(
            "\n\n{}\n{}",
            t("library.smart.leave_out"),
            describe(&draft.leave_out)
        ));
    }
    summary
}

impl SmartEditor {
    fn preview_count(
        &self,
        draft: &irori_services::SmartCategory,
        count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let primary_ink = legible(c.primary, &[cx.theme().popover], TEXT_CONTRAST, cx);
        let summary_draft = draft.clone();
        h_flex()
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
            .tooltip(move |w, cx| Tooltip::new(rules_summary(&summary_draft, cx)).build(w, cx))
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
            }))
    }
}
