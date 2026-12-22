//! GPUI rendering for [`super::CollectionDialog`]: appearance row, tag/genre
//! chips, virtualized games pane, and dialog footer.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::search::tag_key;
use irori_services::{Rule, SmartCategory};
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::super::categories::NameError;
use super::super::collection_look::{capsule_input, icon_capsule, removable_pill, tonal_panel};
use super::super::{
    CapsuleBtnExt as _, centered_empty, error_xs, footer_bar, muted_xs, outline_btn, primary_btn,
    selectable_pill, text,
};
use super::{CollectionDialog, match_count_label};

impl CollectionDialog {
    fn render_colour_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.look.render_colour(|this| &mut this.look, cx)),
            )
            .child(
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
            )
            .into_any_element()
    }

    fn render_games_column(
        &mut self,
        draft: &SmartCategory,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = text(&self.game_search, cx);
        let query_lower = query.to_lowercase();
        self.sync_games_list(draft, &query_lower, window.rem_size(), cx);

        let active_count = self.preview.as_ref().map_or(0, |p| p.unified.active_count);
        let sizes = self
            .games_cache
            .as_ref()
            .map_or_else(|| Rc::new(Vec::new()), |c| c.sizes.clone());
        let is_empty = sizes.is_empty();
        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);

        let body: AnyElement = if is_empty {
            if !query_lower.is_empty() {
                div()
                    .debug_selector(|| "collection-games-no-match".into())
                    .w_full()
                    .py_6()
                    .px_3()
                    .flex()
                    .justify_center()
                    .child(muted_xs(
                        t_args("library.collection.no_games_match", &[("query", &query)]),
                        cx,
                    ))
                    .into_any_element()
            } else {
                centered_empty(
                    IconName::LibraryBig,
                    t("library.collection.games_empty"),
                    None,
                    cx,
                )
                .debug_selector(|| "collection-games-empty".into())
                .size_full()
                .px_4()
                .into_any_element()
            }
        } else {
            div()
                .size_full()
                .p_2()
                .pr_3()
                .child(
                    v_virtual_list(
                        cx.entity(),
                        "collection-games-virtual-list",
                        sizes,
                        |this, range, _, cx| this.render_games_rows(range, cx),
                    )
                    .track_scroll(&self.games_scroll)
                    .size_full(),
                )
                .into_any_element()
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        muted_xs(t("library.collection.games_heading"), cx)
                            .font_semibold()
                            .debug_selector(|| "collection-games-heading".into()),
                    )
                    .when(active_count > 0, |el| {
                        el.child(
                            div()
                                .debug_selector(|| "collection-games-count".into())
                                .text_xs()
                                .font_medium()
                                .text_color(active_fg)
                                .child(active_count.to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .debug_selector(|| "collection-game-search".into())
                    .child(icon_capsule(
                        &self.game_search,
                        IconName::Search,
                        true,
                        true,
                        window,
                        cx,
                    )),
            )
            .child(
                tonal_panel(0.24, cx)
                    .debug_selector(|| "collection-games-viewport".into())
                    .overflow_hidden()
                    .child(
                        div()
                            .id("collection-games-picker")
                            .debug_selector(|| "collection-games-picker".into())
                            .relative()
                            .w_full()
                            .h(rems(15.5))
                            .child(body)
                            .when(!is_empty, |el| el.vertical_scrollbar(&self.games_scroll)),
                    ),
            )
            .into_any_element()
    }
}

impl Render for CollectionDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = self.draft(cx);
        let count = self.ensure_preview(&draft, cx);
        let name = self.name_result(cx);
        let query = text(&self.tag_input, cx);
        let (query_key, query_lower) = (tag_key(&query), query.to_lowercase());
        let picked_keys: HashSet<String> = self.picked.iter().map(|p| tag_key(p)).collect();

        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);
        let colour_row = self.render_colour_picker(cx);
        let icon_picker = self.look.render_icon(
            |this| &mut this.look,
            Some(|this: &mut Self| this.icon_customized = true),
            cx,
        );
        let games_column = self.render_games_column(&draft, window, cx);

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
            .filter(|(k, label)| {
                query_key.is_empty()
                    || k.contains(&query_key)
                    || label.to_lowercase().contains(&query_lower)
            })
            .enumerate()
            .map(|(ix, (key, label))| {
                let (click_label, slug) = (label.clone(), key.clone());
                selectable_pill(
                    SharedString::from(format!("collection-tag-{ix}")),
                    label.clone().into(),
                    picked_keys.contains(key),
                    cx,
                )
                .debug_selector(move || format!("collection-tag-{slug}"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.toggle_term(click_label.clone(), w, cx);
                }))
                .into_any_element()
            })
            .collect();

        let tags_column = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(muted_xs(t("library.collection.tags_heading"), cx).font_semibold())
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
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
            .when(!picked_chips.is_empty(), |el| {
                el.child(h_flex().w_full().flex_wrap().gap_1().children(picked_chips))
            })
            .child(
                tonal_panel(0.24, cx)
                    .debug_selector(|| "collection-tag-viewport".into())
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .id("collection-tag-picker")
                            .debug_selector(|| "collection-tag-picker".into())
                            .w_full()
                            .h(rems(15.5))
                            .overflow_y_scrollbar()
                            .p_2()
                            .pr_3()
                            .child(
                                h_flex()
                                    .w_full()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .children(suggestion_chips),
                            ),
                    ),
            );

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
            .child(
                v_flex()
                    .gap_1()
                    .child(capsule_input(
                        &self.name,
                        Some(
                            Icon::new(preview_glyph)
                                .small()
                                .text_color(preview_tint)
                                .into_any_element(),
                        ),
                        false,
                        false,
                        window,
                        cx,
                    ))
                    .when(name == Err(NameError::Exists), |el| {
                        el.child(error_xs(NameError::Exists.message(), cx))
                    }),
            )
            .child(
                tonal_panel(0.24, cx)
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .child(colour_row)
                    .child(icon_picker)
                    .child(self.render_music_section(cx)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_start()
                    .child(tags_column)
                    .child(games_column),
            )
            .child(
                footer_bar(
                    Some(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(count_pill)
                            .child(
                                outline_btn(
                                    "collection-advanced-rules",
                                    t("library.categories.edit_rules"),
                                    cx.listener(move |this, _, window, cx| {
                                        let mut draft = this.draft(cx);
                                        draft.manual_only = false;
                                        if let [first, second] = draft.rules.as_slice()
                                            && let (
                                                Some(Rule::Tags { tags }),
                                                Some(Rule::Genre { genres }),
                                            ) = (&first.rule, &second.rule)
                                            && tags == genres
                                        {
                                            draft.rules.truncate(1);
                                        }
                                        window.close_dialog(cx);
                                        super::super::smart::open_smart_category_editor(
                                            editing_id.clone(),
                                            Some(draft),
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                                .with_size(Size::XSmall)
                                .with_icon(IconName::Settings2),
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
