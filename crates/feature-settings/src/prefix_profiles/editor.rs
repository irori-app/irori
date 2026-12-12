//! Custom Winetricks profile editor shelf with grouped preset bundles and
//! an always-visible search bar backed by the cached Winetricks catalog.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems, uniform_list,
};
use irori_core::prefix_profiles::PREFIX_VERB_GROUPS;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};
use irori_ui::{Route, backend, navigate};

use crate::widgets::{CAPSULE_RADIUS, capsule_input_shell, muted, neutral_pill_tag};
use crate::winetricks::filter_verbs;

use super::{PrefixProfilePicker, group_label};

/// Row height for virtualized Winetricks catalog entries.
const CATALOG_ROW_REM: f32 = 1.9;
/// Maximum catalog rows visible at once before scrolling.
const MAX_VISIBLE_ROWS: usize = 7;

impl PrefixProfilePicker {
    pub(super) fn render_custom_editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted_fg, fg, danger, primary) = (
            theme.muted_foreground,
            theme.foreground,
            theme.danger,
            theme.primary,
        );
        let border = hairline_color(cx);
        let pill_border = hairline_strong(cx);
        let hover = hover_wash(cx);
        let active_fg = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let mono = theme.mono_font_family.clone();

        let group_chips = h_flex()
            .gap_1p5()
            .flex_wrap()
            .children(PREFIX_VERB_GROUPS.iter().map(|group| {
                let all_on = group.verbs.iter().all(|v| self.has_draft_verb(v));
                let verbs = group.verbs;
                h_flex()
                    .id(ElementId::Name(format!("prefix-group-{}", group.id).into()))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .items_center()
                    .gap_1()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .when(all_on, |el| {
                        el.bg(primary.opacity(0.16))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_medium()
                    })
                    .when(!all_on, |el| {
                        el.border_color(pill_border)
                            .text_color(muted_fg)
                            .hover(move |s| s.bg(hover).text_color(fg))
                    })
                    .child(
                        Icon::new(if all_on {
                            IconName::Check
                        } else {
                            IconName::Plus
                        })
                        .xsmall(),
                    )
                    .child(group_label(group.id))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if all_on { active_fg } else { muted_fg })
                            .opacity(0.8)
                            .child(group.verbs.len().to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_draft_group(verbs, cx);
                    }))
            }));

        // Currently selected draft verbs shown as compact removable chips.
        let selected_chips = (!self.draft_verbs.is_empty()).then(|| {
            h_flex()
                .gap_1p5()
                .flex_wrap()
                .children(self.draft_verbs.iter().map(|verb| {
                    let v_click = verb.clone();
                    h_flex()
                        .id(ElementId::Name(format!("prefix-sel-{verb}").into()))
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .items_center()
                        .gap_1()
                        .px_2p5()
                        .py_0p5()
                        .rounded_full()
                        .border_1()
                        .bg(primary.opacity(0.16))
                        .border_color(primary)
                        .text_color(active_fg)
                        .text_xs()
                        .font_family(mono.clone())
                        .font_medium()
                        .child(verb.clone())
                        .child(Icon::new(IconName::Close).size(rems(0.65)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_draft_verb(&v_click, cx);
                        }))
                }))
        });

        let query = self.verb_input.read(cx).value().trim().to_string();
        let show_catalog = self.browse_open || !query.is_empty();

        // Scrollable filterable catalog (opens immediately on clicking the search icon or input).
        let catalog_list = show_catalog.then(|| {
            if let Some(catalog) = self.catalog.as_ref() {
                let hits = filter_verbs(catalog, &query, None);
                if hits.is_empty() {
                    return v_flex().w_full().px_2p5().py_1p5().child(
                        muted(
                            t_args("settings.winetricks.no_match", &[("query", query.as_str())]),
                            cx,
                        )
                        .text_xs(),
                    );
                }
                let count = hits.len();
                let list_h = rems(CATALOG_ROW_REM * count.clamp(1, MAX_VISIBLE_ROWS) as f32);
                let catalog_arc = Arc::clone(catalog);
                let hits_arc = Arc::new(hits);
                let list = uniform_list(
                    "prefix-verb-catalog-list",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let theme = cx.theme();
                        let (muted_fg, fg, primary) =
                            (theme.muted_foreground, theme.foreground, theme.primary);
                        let border = hairline_color(cx);
                        let hover = hover_wash(cx);
                        let active_fg = legible(
                            primary,
                            &[theme.background, theme.secondary],
                            TEXT_CONTRAST,
                            cx,
                        );
                        let mono = theme.mono_font_family.clone();
                        range
                            .map(|row_ix| {
                                let idx = hits_arc[row_ix];
                                let v = &catalog_arc[idx];
                                let name = v.name.clone();
                                let name_click = name.clone();
                                let desc = v.description.clone();
                                let selected = this.has_draft_verb(&name);
                                h_flex()
                                    .id(ElementId::Name(format!("prefix-cat-{name}").into()))
                                    .keyboard_focusable(cx)
                                    .cursor_pointer()
                                    .w_full()
                                    .h(rems(CATALOG_ROW_REM))
                                    .px_2p5()
                                    .pr_4()
                                    .gap_2()
                                    .items_center()
                                    .when(row_ix > 0, |d| d.border_t_1().border_color(border))
                                    .when(selected, |d| d.bg(primary.opacity(0.14)))
                                    .hover(move |s| s.bg(hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_draft_verb(&name_click, cx);
                                    }))
                                    .child(
                                        Icon::new(if selected {
                                            IconName::Check
                                        } else {
                                            IconName::Plus
                                        })
                                        .xsmall()
                                        .text_color(if selected { active_fg } else { muted_fg }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .font_medium()
                                            .flex_shrink_0()
                                            .text_color(if selected { active_fg } else { fg })
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(desc),
                                    )
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.catalog_scroll)
                .w_full()
                .h(list_h);

                v_flex().w_full().child(
                    div()
                        .relative()
                        .w_full()
                        .h(list_h)
                        .overflow_hidden()
                        .rounded_md()
                        .bg(theme.background.opacity(0.55))
                        .border_1()
                        .border_color(border)
                        .child(list)
                        .child(
                            div().absolute().inset_0().child(
                                Scrollbar::vertical(&self.catalog_scroll)
                                    .id("prefix-verb-catalog-scrollbar")
                                    .viewport_from_layout(),
                            ),
                        ),
                )
            } else if self.catalog_loading {
                v_flex()
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .child(muted(t("settings.common.loading"), cx).text_xs())
            } else {
                // Fallback when winetricks binary is unavailable: show curated verbs filtered by query.
                let q_low = query.to_lowercase();
                let curated = PREFIX_VERB_GROUPS
                    .iter()
                    .flat_map(|g| g.verbs.iter().copied())
                    .filter(|v| q_low.is_empty() || v.to_lowercase().contains(&q_low));
                v_flex()
                    .w_full()
                    .child(h_flex().gap_1p5().flex_wrap().children(curated.map(|verb| {
                        let selected = self.has_draft_verb(verb);
                        let v_str = verb.to_string();
                        h_flex()
                            .id(ElementId::Name(format!("prefix-verb-{verb}").into()))
                            .keyboard_focusable(cx)
                            .cursor_pointer()
                            .items_center()
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .border_1()
                            .text_xs()
                            .font_family(mono.clone())
                            .when(selected, |el| {
                                el.bg(primary.opacity(0.16))
                                    .border_color(primary)
                                    .text_color(active_fg)
                                    .font_medium()
                            })
                            .when(!selected, |el| {
                                el.border_color(pill_border)
                                    .text_color(muted_fg)
                                    .hover(move |s| s.bg(hover).text_color(fg))
                            })
                            .child(verb)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_draft_verb(&v_str, cx);
                            }))
                    })))
            }
        });

        let save_label = if self.editing_id.is_some() {
            t("settings.prefix_profile.update_profile")
        } else {
            t("settings.prefix_profile.save_profile")
        };

        let delete_btn = self.editing_id.as_ref().and_then(|edit_id| {
            let app = backend(cx).settings.app();
            app.prefix_profiles
                .iter()
                .find(|p| p.id == *edit_id)
                .cloned()
                .map(|profile| {
                    Button::new("prefix-profile-delete-editing")
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Trash)
                        .label(t("settings.prefix_profile.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_delete_custom(profile.clone(), window, cx);
                        }))
                })
        });

        let search_btn = Button::new("prefix-verb-browse-toggle")
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Search)
            .accessibility_label(t("settings.winetricks.search_label"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.browse_open = !this.browse_open;
                if this.browse_open {
                    this.ensure_catalog_loaded(cx);
                }
                cx.notify();
            }));

        div()
            .id("prefix-profile-custom-editor")
            .debug_selector(|| "prefix-profile-custom-editor".into())
            .flex()
            .flex_col()
            .w_full()
            .rounded_lg()
            .bg(theme.muted.opacity(0.45))
            .gap_3()
            .p_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        capsule_input_shell(cx).flex_1().min_w_40().child(
                            Input::new(&self.name_input)
                                .id("prefix-profile-name-input")
                                .appearance(false)
                                .aria_label(t("settings.prefix_profile.custom_name_label")),
                        ),
                    )
                    .child(
                        Button::new("prefix-profile-save")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(save_label)
                            .disabled(self.draft_verbs.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_custom_profile(window, cx);
                            })),
                    )
                    .children(delete_btn)
                    .child(
                        Button::new("prefix-profile-cancel")
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.custom_open = false;
                                this.browse_open = false;
                                this.editing_id = None;
                                this.error = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().h_px().w_full().bg(border))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(muted_fg)
                                    .child(t("settings.prefix_profile.presets_heading")),
                            )
                            .when(!self.draft_verbs.is_empty(), |row| {
                                row.child(neutral_pill_tag(
                                    t_args(
                                        "settings.prefix_profile.selected_count",
                                        &[("count", &self.draft_verbs.len().to_string())],
                                    ),
                                    cx,
                                ))
                            }),
                    )
                    .child(group_chips)
                    .children(selected_chips),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .child(
                                capsule_input_shell(cx).flex_1().min_w_40().child(
                                    Input::new(&self.verb_input)
                                        .id("prefix-profile-verb-input")
                                        .appearance(false)
                                        .prefix(search_btn)
                                        .aria_label(t("settings.prefix_profile.custom_verb_label")),
                                ),
                            )
                            .child(
                                Button::new("prefix-profile-add-verb")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Plus)
                                    .label(t("settings.prefix_profile.add_verb"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_manual_verb(window, cx);
                                    })),
                            ),
                    )
                    .children(catalog_list),
            )
            .when_some(self.error.clone(), |col, err| {
                col.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(danger)
                        .child(Icon::new(IconName::CircleAlert).xsmall())
                        .child(err),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(muted(t("settings.prefix_profile.new_prefix_only"), cx).text_xs())
                    .when_some(
                        match &self.target {
                            crate::form::FormTarget::Game(id) => Some(id.clone()),
                            _ => None,
                        },
                        |row, game_id| {
                            row.child(
                                Button::new("prefix-profile-custom-open-tools")
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Hammer)
                                    .label(t("settings.prefix_profile.apply_in_tools"))
                                    .on_click(move |_, _, cx| {
                                        navigate(
                                            Route::GameSettings(game_id.clone(), "tools".into()),
                                            cx,
                                        );
                                    }),
                            )
                        },
                    ),
            )
    }
}
