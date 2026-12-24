//! The selected mod's details: where it came from, its size, what it needs,
//! and every file it shares with another mod, with the one the game gets.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, SharedString, Styled,
    Window, div, rems,
};
use irori_mods::{FileConflict, ModEntry};
use irori_services_mods::ModsView;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{surface, surface_box};
use irori_ui::theme::UiColors;

use super::{ModsPanel, muted_sm, muted_xs, source_label, vlist_sizes};

/// Height of one conflict row, in rems.
const FILE_ROW_REMS: f32 = 2.25;
const VISIBLE_FILES: usize = 8;

impl ModsPanel {
    pub(super) fn render_details(
        &mut self,
        view: &Arc<ModsView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let m = view.list.get(self.selected.as_deref()?)?.clone();
        let name_of = |id: &str| {
            view.list
                .get(id)
                .map(|m| m.name.clone())
                .unwrap_or_else(|| id.to_string())
        };
        let files: Vec<FileConflict> = view
            .conflicts
            .files
            .iter()
            .filter(|f| f.mods.contains(&m.id))
            .cloned()
            .collect();
        let standing = self.render_standing(view, &m, &name_of, cx);
        let file_list =
            (!files.is_empty()).then(|| self.render_conflict_files(view, files, window, cx));
        let mut facts = vec![
            (t("game.mods.detail_source"), source_label(&m.source)),
            (
                t("game.mods.detail_files"),
                t_args(
                    "game.mods.detail_files_value",
                    &[
                        ("count", &m.files.to_string()),
                        ("size", &irori_core::util::format_bytes(m.size)),
                    ],
                ),
            ),
        ];
        if let Some(v) = &m.version {
            facts.push((t("game.mods.detail_version"), v.clone().into()));
        }
        if let Some(a) = &m.author {
            facts.push((t("game.mods.detail_author"), a.clone().into()));
        }
        if let Some(date) = m.installed_at.get(..10) {
            facts.push((t("game.mods.detail_installed"), date.to_string().into()));
        }
        if !m.dependencies.is_empty() {
            facts.push((
                t("game.mods.detail_needs"),
                m.dependencies.join(", ").into(),
            ));
        }
        let page = m.source.page_url().and_then(|u| irori_ui::web_url(&u));
        let muted = UiColors::of(cx).muted;
        Some(
            surface(cx)
                .id("mod-details")
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_semibold()
                                .child(m.name.clone()),
                        )
                        .when_some(page, |row, url| {
                            row.child(
                                Button::new("mod-page")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::ExternalLink)
                                    .label(t("game.mods.open_page"))
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            )
                        }),
                )
                .when_some(m.summary.clone(), |col, s| col.child(muted_sm(s, cx)))
                .child(
                    v_flex()
                        .gap_1()
                        .children(facts.into_iter().map(|(label, value)| {
                            h_flex()
                                .gap_3()
                                .text_sm()
                                .child(
                                    div()
                                        .w(rems(7.))
                                        .flex_shrink_0()
                                        .text_color(muted)
                                        .child(label),
                                )
                                .child(div().flex_1().min_w_0().truncate().child(value))
                        })),
                )
                .child(standing)
                .children(file_list)
                .into_any_element(),
        )
    }

    /// One line per mod this one beats or loses to.
    fn render_standing(
        &self,
        view: &ModsView,
        m: &ModEntry,
        name_of: &dyn Fn(&str) -> String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let line = |icon: IconName, text: SharedString, color| {
            h_flex()
                .gap_2()
                .items_start()
                .text_sm()
                .child(Icon::new(icon).small().text_color(color))
                .child(div().flex_1().min_w_0().child(text))
        };
        let mut lines = Vec::new();
        if !m.enabled {
            lines.push(line(IconName::Info, t("game.mods.disabled_note"), c.muted));
        } else {
            let mut has_conflict = false;
            if let Some(conf) = view.conflicts.of(&m.id) {
                has_conflict =
                    conf.hidden || !conf.wins_over.is_empty() || !conf.loses_to.is_empty();
                if conf.hidden {
                    lines.push(line(
                        IconName::TriangleAlert,
                        t("game.mods.hidden_note"),
                        c.warning,
                    ));
                }
                for (other, n) in &conf.wins_over {
                    lines.push(line(
                        IconName::ArrowUp,
                        super::counted(
                            "game.mods.wins_over_one",
                            "game.mods.wins_over_other",
                            *n,
                            &[("name", &name_of(other))],
                        ),
                        c.success,
                    ));
                }
                for (other, n) in &conf.loses_to {
                    lines.push(line(
                        IconName::ArrowDown,
                        super::counted(
                            "game.mods.loses_to_one",
                            "game.mods.loses_to_other",
                            *n,
                            &[("name", &name_of(other))],
                        ),
                        c.warning,
                    ));
                }
                if conf.game_files > 0 {
                    lines.push(line(
                        IconName::Replace,
                        super::counted(
                            "game.mods.replaces_game_files_one",
                            "game.mods.replaces_game_files_other",
                            conf.game_files,
                            &[],
                        ),
                        c.muted,
                    ));
                }
            }
            if !has_conflict {
                lines.push(line(
                    IconName::CircleCheck,
                    t("game.mods.no_conflicts"),
                    c.success,
                ));
            }
        }
        v_flex().gap_1().children(lines).into_any_element()
    }

    fn render_conflict_files(
        &mut self,
        view: &Arc<ModsView>,
        files: Vec<FileConflict>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = files.len();
        let names = Rc::new(
            files
                .iter()
                .map(|f| {
                    let winner = view
                        .list
                        .get(f.winner())
                        .map(|m| m.name.clone())
                        .unwrap_or_default();
                    (f.path.clone(), winner)
                })
                .collect::<Vec<_>>(),
        );
        let list = v_virtual_list(
            cx.entity(),
            "mod-conflict-files",
            vlist_sizes(count, FILE_ROW_REMS, window),
            move |_, range: Range<usize>, _, cx| {
                let c = UiColors::of(cx);
                let mono = cx.theme().mono_font_family.clone();
                range
                    .filter_map(|ix| {
                        let (path, winner) = names.get(ix)?;
                        Some(
                            h_flex()
                                .h(rems(FILE_ROW_REMS))
                                .px_3()
                                .gap_3()
                                .items_center()
                                .text_xs()
                                .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(mono.clone())
                                        .child(path.clone()),
                                )
                                .child(
                                    muted_xs(
                                        t_args("game.mods.file_from", &[("name", winner)]),
                                        cx,
                                    )
                                    .flex_shrink_0()
                                    .max_w(rems(14.))
                                    .truncate(),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect()
            },
        )
        .size_full();
        v_flex()
            .gap_1()
            .child(
                muted_xs(
                    t_args("game.mods.shared_files", &[("count", &count.to_string())]),
                    cx,
                )
                .font_semibold(),
            )
            .child(
                surface_box(cx)
                    .w_full()
                    .h(rems(FILE_ROW_REMS * count.min(VISIBLE_FILES) as f32))
                    .overflow_hidden()
                    .child(list),
            )
            .into_any_element()
    }
}
