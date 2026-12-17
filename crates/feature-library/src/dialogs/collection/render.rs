//! GPUI rendering for [`super::CollectionDialog`]: appearance row, tag/genre
//! chips, virtualized games pane, and dialog footer.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex, v_virtual_list,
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
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use super::super::categories::NameError;
use super::super::collection_look::{capsule_input, render_colour_picker, render_icon_picker};
use super::super::text;
use super::CollectionDialog;

impl CollectionDialog {
    fn render_colour_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let picker = render_colour_picker(
            self.colour.as_deref(),
            self.color_popover_open,
            self.color_wheel.clone(),
            |this, _, cx| this.set_colour(None, cx),
            |this, c, _, cx| this.set_colour(Some(c.to_owned()), cx),
            |this, open, window, cx| this.on_colour_popover_toggle(open, window, cx),
            cx,
        );
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_3()
            .child(div().flex_1().min_w_0().child(picker))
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

    fn render_games_column(
        &mut self,
        draft: &SmartCategory,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rem_size = window.rem_size();
        let query = text(&self.game_search, cx);
        let query_lower = query.to_lowercase();
        self.sync_games_list(draft, &query_lower, rem_size, cx);

        let active_count = self
            .preview
            .as_ref()
            .map_or(0, |prev| prev.unified.active_count);
        let sizes = self
            .games_cache
            .as_ref()
            .map(|cache| cache.sizes.clone())
            .unwrap_or_else(|| Rc::new(Vec::new()));
        let is_empty = sizes.is_empty();

        let theme = cx.theme();
        let primary = theme.primary;
        let active_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let muted = theme.muted_foreground;
        let picker_bg = theme.secondary.opacity(0.24);
        let hairline = hairline_color(cx);

        let body: AnyElement = if is_empty {
            if !query_lower.is_empty() {
                div()
                    .debug_selector(|| "collection-games-no-match".into())
                    .w_full()
                    .py_6()
                    .px_3()
                    .text_xs()
                    .text_color(muted)
                    .flex()
                    .justify_center()
                    .child(t_args(
                        "library.collection.no_games_match",
                        &[("query", query.as_str())],
                    ))
                    .into_any_element()
            } else {
                v_flex()
                    .debug_selector(|| "collection-games-empty".into())
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .px_4()
                    .child(
                        div()
                            .size_9()
                            .rounded_full()
                            .bg(theme.background)
                            .border_1()
                            .border_color(hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::LibraryBig).small().text_color(muted)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .text_center()
                            .child(t("library.collection.games_empty")),
                    )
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
                        div()
                            .debug_selector(|| "collection-games-heading".into())
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("library.collection.games_heading")),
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
                    .child(capsule_input(
                        &self.game_search,
                        Some(
                            Icon::new(IconName::Search)
                                .xsmall()
                                .text_color(muted)
                                .into_any_element(),
                        ),
                        true,
                        true,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .debug_selector(|| "collection-games-viewport".into())
                    .w_full()
                    .rounded(rems(0.75))
                    .bg(picker_bg)
                    .border_1()
                    .border_color(hairline)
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
        let can_save = name.is_ok();
        let query = text(&self.tag_input, cx);
        let query_key = tag_key(&query);
        let query_lower = query.to_lowercase();
        let picked_keys: HashSet<String> = self.picked.iter().map(|p| tag_key(p)).collect();

        let theme = cx.theme();
        let primary = theme.primary;
        let active_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hairline = hairline_color(cx);
        let idle_bg = theme.secondary.opacity(0.35);
        let hover_bg = theme.secondary.opacity(0.8);
        let picker_bg = theme.secondary.opacity(0.24);
        let danger = theme.danger;

        let colour_row = self.render_colour_picker(cx);
        let icon_picker = self.render_icon_picker(cx);
        let games_column = self.render_games_column(&draft, window, cx);
        let has_picked = !self.picked.is_empty();
        let picked_chips: Vec<AnyElement> = self
            .picked
            .iter()
            .enumerate()
            .map(|(ix, label)| {
                let remove_label = label.clone();
                h_flex()
                    .id(SharedString::from(format!("collection-picked-{ix}")))
                    .items_center()
                    .gap_1()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(primary.opacity(0.18))
                    .border_1()
                    .border_color(primary.opacity(0.65))
                    .text_xs()
                    .font_semibold()
                    .text_color(active_fg)
                    .cursor_pointer()
                    .child(label.clone())
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_term(remove_label.clone(), window, cx);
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
                let selected = picked_keys.contains(key);
                let click_label = label.clone();
                let slug = key.clone();
                h_flex()
                    .id(SharedString::from(format!("collection-tag-{ix}")))
                    .debug_selector(move || format!("collection-tag-{slug}"))
                    .max_w_full()
                    .min_w_0()
                    .items_center()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .text_xs()
                    .when(selected, |el| {
                        el.bg(primary.opacity(0.18))
                            .border_color(primary.opacity(0.65))
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |el| {
                        el.bg(idle_bg)
                            .border_color(hairline)
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .child(div().min_w_0().truncate().child(label.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_term(click_label.clone(), window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let editing_id = self.id.clone();
        let count_label = match count {
            0 => t("library.collection.zero_games"),
            1 => t("library.smart.matches_one"),
            n => t_args("library.smart.matches_other", &[("count", &n.to_string())]),
        };

        let tags_column = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .child(t("library.collection.tags_heading")),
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
                            .debug_selector(|| "collection-tag-input".into())
                            .child(capsule_input(&self.tag_input, None, true, true, window, cx)),
                    )
                    .child(
                        Button::new("collection-add-tag")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::Plus)
                            .label(t("library.collection.add_tag"))
                            .disabled(query.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_typed_tag(window, cx);
                            })),
                    ),
            )
            .when(has_picked, |el| {
                el.child(h_flex().w_full().flex_wrap().gap_1().children(picked_chips))
            })
            .child(
                div()
                    .debug_selector(|| "collection-tag-viewport".into())
                    .w_full()
                    .rounded(rems(0.75))
                    .bg(picker_bg)
                    .border_1()
                    .border_color(hairline)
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
            Pill::tonal(count_label, PillTone::Primary).mono()
        } else {
            Pill::neutral(count_label).mono()
        };

        let preview_glyph =
            irori_ui::categories::icon_by_name(self.icon.as_deref(), IconName::Sparkles);
        let preview_tint =
            irori_ui::categories::colour(self.colour.as_deref(), cx).unwrap_or(active_fg);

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
                        el.child(
                            div()
                                .text_xs()
                                .text_color(danger)
                                .child(NameError::Exists.message()),
                        )
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .rounded(rems(0.75))
                    .bg(picker_bg)
                    .border_1()
                    .border_color(hairline)
                    .child(colour_row)
                    .child(icon_picker),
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
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
                    .child(
                        h_flex().items_center().gap_2().child(count_pill).child(
                            Button::new("collection-advanced-rules")
                                .xsmall()
                                .outline()
                                .rounded_full()
                                .icon(IconName::Settings2)
                                .label(t("library.categories.edit_rules"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let id = editing_id.clone();
                                    let mut draft = this.draft(cx);
                                    draft.manual_only = false;
                                    // `Rule::Tags` matches both store tags and genres, so drop
                                    // the mirrored `Rule::Genre` row created by the simple dialog.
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
                                        id,
                                        Some(draft),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("collection-cancel")
                                    .outline()
                                    .rounded_full()
                                    .label(t("library.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("collection-save")
                                    .primary()
                                    .rounded_full()
                                    .icon(if self.id.is_some() {
                                        IconName::Check
                                    } else {
                                        IconName::Plus
                                    })
                                    .label(if self.id.is_some() {
                                        t("library.common.save")
                                    } else {
                                        t("library.collection.create")
                                    })
                                    .disabled(!can_save)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}
