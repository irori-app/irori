//! GPUI rendering for [`super::CollectionDialog`]: appearance row, tag/genre
//! chips, virtualized games pane, and dialog footer.

use std::collections::HashSet;

use gpui_kit::assets::IconName;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::search::tag_key;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::super::categories::NameError;
use super::super::collection_look::{capsule_input, removable_pill, tonal_panel};
use super::super::{
    CapsuleBtnExt as _, error_xs, footer_bar, muted_xs, outline_btn, primary_btn, selectable_pill,
    text,
};
use super::{CollectionDialog, GamesEditor, match_count_label};

impl Render for CollectionDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = self.draft(cx);
        let count = self.pane.ensure_preview(&draft, cx);
        let name = self.name_result(cx);
        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);
        let colour_row = self.look.render_colour(|this| &mut this.look, cx);
        let icon_picker = self.look.render_icon(
            |this| &mut this.look,
            Some(|this: &mut Self| this.icon_customized = true),
            cx,
        );
        let games_column = self.render_games_column(&draft, window, cx);

        let tags_column = self.tag_column(window, cx);
        let count_pill = if count > 0 {
            Pill::tonal(match_count_label(count), PillTone::Primary).mono()
        } else {
            Pill::neutral(match_count_label(count)).mono()
        };
        let preview_glyph =
            irori_ui::categories::icon_by_name(self.look.icon.as_deref(), IconName::Sparkles);
        let preview_tint =
            irori_ui::categories::colour(self.look.colour.as_deref(), cx).unwrap_or(active_fg);
        let editing_id = self.id.clone();

        v_flex()
            .id("collection-dialog")
            .debug_selector(|| "collection-dialog".into())
            .w_full()
            .gap_3()
            .child(irori_ui::style::max_h_scroll(
                "collection-body",
                (irori_ui::style::visible_size(window).height - window.rem_size() * 9.)
                    .max(window.rem_size() * 9.),
                div().w_full().child(
                    v_flex()
                        .w_full()
                        .gap_3()
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    self.pane.banner.render(
                                        &self.name,
                                        h_flex()
                                            .size(rems(2.65))
                                            .rounded(rems(0.8))
                                            .items_center()
                                            .justify_center()
                                            .bg(preview_tint.opacity(0.18))
                                            .child(
                                                Icon::new(preview_glyph).text_color(preview_tint),
                                            )
                                            .into_any_element(),
                                        preview_tint,
                                        window,
                                        cx,
                                    ),
                                )
                                .when(name == Err(NameError::Exists), |el| {
                                    el.child(error_xs(NameError::Exists.message(), cx))
                                }),
                        )
                        .child(super::super::collection_look::appearance(
                            colour_row,
                            icon_picker,
                            self.render_music_section(cx),
                            div()
                                .flex_none()
                                .debug_selector(|| "collection-pin-sidebar".into())
                                .child(
                                    Switch::new("collection-pin-sidebar")
                                        .small()
                                        .label(t("library.categories.pin"))
                                        .checked(self.pinned)
                                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                            this.pinned = *checked;
                                            cx.notify();
                                        })),
                                ),
                            cx,
                        ))
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                .items_start()
                                .child(tags_column)
                                .child(games_column),
                        ),
                ),
            ))
            .child(
                footer_bar(
                    Some(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(count_pill)
                            .child(
                                div()
                                    .debug_selector(|| "collection-advanced-rules".into())
                                    .child(
                                        outline_btn(
                                            "collection-advanced-rules",
                                            t("library.categories.edit_rules"),
                                            cx.listener(move |this, _, window, cx| {
                                                let draft = this.draft(cx);
                                                window.close_dialog(cx);
                                                super::super::smart::open_smart_category_editor(
                                                    editing_id.clone(),
                                                    Some(draft),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        )
                                        .with_size(Size::Small)
                                        .with_icon(IconName::Settings2),
                                    ),
                            )
                            .into_any_element(),
                    ),
                    vec![
                        outline_btn(
                            "collection-cancel",
                            t("library.common.cancel"),
                            |_, w, cx| w.close_dialog(cx),
                        )
                        .with_size(Size::Medium)
                        .into_any_element(),
                        primary_btn(
                            "collection-save",
                            if self.id.is_some() {
                                t("library.common.save")
                            } else {
                                t("library.collection.create")
                            },
                            cx.listener(|this, _, w, cx| this.save(w, cx)),
                        )
                        .with_size(Size::Medium)
                        .with_icon(if self.id.is_some() {
                            IconName::Check
                        } else {
                            IconName::Plus
                        })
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

impl CollectionDialog {
    fn render_music_section(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        use super::super::media_picker::{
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
                        id_prefix: "collection-music",
                        path: self.music.as_deref(),
                        track_count: self.music_tracks,
                        missing: self.music_missing,
                    },
                    cx.listener(|_, _, w, cx| {
                        let fut =
                            pick_media_file(MediaKind::Audio, t("library.media.pick_audio"), cx);
                        cx.spawn_in(w, async move |this, cx| {
                            if let Some(p) = fut.await {
                                this.update_in(cx, |this, _, cx| {
                                    remember_dir(MediaKind::Audio, &p, false, cx);
                                    this.set_music(Some(p.to_string_lossy().into_owned()), cx);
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
                                    this.set_music(Some(p.to_string_lossy().into_owned()), cx);
                                })
                                .ok();
                            }
                        })
                        .detach();
                    }),
                    cx.listener(|this, _, _, cx| {
                        irori_ui::ambient_media::stop_audition(cx);
                        this.set_music(None, cx);
                    }),
                    cx,
                )
                .on_drop(cx.listener(
                    |this, paths: &gpui_kit::ExternalPaths, _, cx| {
                        if let Some((p, is_dir)) = first_music_drop(paths.paths()) {
                            remember_dir(MediaKind::Audio, &p, is_dir, cx);
                            this.set_music(Some(p.to_string_lossy().into_owned()), cx);
                        }
                    },
                )),
            )
    }
}

impl CollectionDialog {
    fn tag_column(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let query = text(&self.tag_input, cx);
        let (query_key, query_lower) = (tag_key(&query), query.to_lowercase());
        let picked_keys: HashSet<String> = self.picked.iter().map(|p| tag_key(p)).collect();

        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);
        let picked_chips: Vec<AnyElement> = self
            .picked
            .iter()
            .enumerate()
            .map(|(ix, label)| {
                let remove_label = label.clone();
                removable_pill(
                    format!("collection-picked-{ix}").into(),
                    label.clone().into(),
                    c.primary,
                    active_fg,
                    cx,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.toggle_term(remove_label.clone(), w, cx);
                }))
                .into_any_element()
            })
            .collect();

        let suggestion_chips: Vec<AnyElement> = self
            .suggestions
            .iter()
            .filter(|(k, label, _)| {
                !picked_keys.contains(k)
                    && (query_key.is_empty()
                        || k.contains(&query_key)
                        || label.to_lowercase().contains(&query_lower))
            })
            .enumerate()
            .map(|(ix, (key, label, frequency))| {
                let (click_label, slug) = (label.clone(), key.clone());
                selectable_pill(
                    SharedString::from(format!("collection-tag-{ix}")),
                    label.clone().into(),
                    false,
                    cx,
                )
                .rounded(rems(0.6))
                .min_w_0()
                .overflow_hidden()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .flex_none()
                        .text_color(c.muted)
                        .child(frequency.to_string()),
                )
                .debug_selector(move || format!("collection-tag-{slug}"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.toggle_term(click_label.clone(), w, cx);
                }))
                .into_any_element()
            })
            .collect();

        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(
                h_flex()
                    .gap_2()
                    .min_h(rems(1.65))
                    .items_center()
                    .child(Icon::new(IconName::Tags).xsmall().text_color(active_fg))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("library.collection.tags_heading")),
                    )
                    .child(Pill::neutral(picked_keys.len().to_string().into())),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h(rems(2.))
                            .debug_selector(|| "collection-tag-input".into())
                            .child(capsule_input(&self.tag_input, None, true, true, window, cx)),
                    )
                    .child(
                        outline_btn(
                            "collection-add-tag",
                            t("library.collection.add_tag"),
                            cx.listener(|this, _, w, cx| this.add_typed_tag(w, cx)),
                        )
                        .with_icon(IconName::Plus)
                        .with_disabled(query.is_empty()),
                    ),
            )
            .child(
                tonal_panel(0.24, cx)
                    .debug_selector(|| "collection-tag-viewport".into())
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .id("collection-tag-picker")
                            .debug_selector(|| "collection-tag-picker".into())
                            .w_full()
                            .h(rems(
                                if irori_ui::style::visible_size(window).height
                                    < window.rem_size() * 44.
                                {
                                    10.5
                                } else {
                                    15.5
                                },
                            ))
                            .overflow_y_scrollbar()
                            .p_2()
                            .pr_3()
                            .child(
                                div()
                                    .grid()
                                    .grid_cols(2)
                                    .w_full()
                                    .gap_1p5()
                                    .children(picked_chips)
                                    .children(suggestion_chips),
                            ),
                    ),
            )
    }
}
