//! "Removed games" dialog for [`super::RommDetailPanel`]: lists the RomM games
//! removed from the library with their platform, searchable, and restores
//! them one by one or all at once.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
    VirtualListScrollHandle, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, ScrollStrategy, SharedString, Size, Styled as _,
    Subscription, WeakEntity, Window, div, size,
};
use irori_ui::components::{ModalShellSpec, PillTone, capsule_input_shell, open_modal_shell};
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::store_ports::emulation::RommExcludedGame;
use irori_ui::style::visible_size;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::RommDetailPanel;
use crate::common::{notify_error, notify_success};

const MODAL_WIDTH_REMS: f32 = 40.0;
const ROW_HEIGHT_REMS: f32 = 2.5;
const LIST_MAX_REMS: f32 = 24.0;

/// Display strings for one removed game, built once when the dialog opens.
struct RemovedRow {
    rom_id: u64,
    title: SharedString,
    platform: SharedString,
    identified: bool,
    /// Lowercased title and platform, matched against the search text.
    search_key: String,
}

impl RemovedRow {
    fn new(game: &RommExcludedGame) -> Self {
        let title: SharedString = match game.title.as_deref() {
            Some(title) => title.to_string().into(),
            None => t_args(
                "manage.romm.removed.unidentified",
                &[("id", &game.rom_id.to_string())],
            ),
        };
        let platform: SharedString = match game.platform_name.as_deref() {
            Some(name) => name.to_string().into(),
            None => t("manage.romm.removed.unknown_platform"),
        };
        let search_key = format!("{title} {platform}").to_lowercase();
        Self {
            rom_id: game.rom_id,
            title,
            platform,
            identified: game.title.is_some(),
            search_key,
        }
    }
}

/// Indices of `rows` whose title or platform contains `filter` (all rows when
/// `filter` is blank).
fn matching_rows(rows: &[RemovedRow], filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    rows.iter()
        .enumerate()
        .filter(|(_, row)| needle.is_empty() || row.search_key.contains(&needle))
        .map(|(index, _)| index)
        .collect()
}

struct RemovedGamesDialog {
    rows: Vec<RemovedRow>,
    visible: Rc<Vec<usize>>,
    row_sizes: (usize, Pixels, Rc<Vec<Size<Pixels>>>),
    unidentified: usize,
    filter: String,
    /// Games whose restore is running, so their button shows a spinner.
    restoring: HashSet<u64>,
    filter_input: Entity<InputState>,
    scroll: VirtualListScrollHandle,
    panel: WeakEntity<RommDetailPanel>,
    lang: LanguageStamp,
    _filter_sub: Subscription,
}

impl RemovedGamesDialog {
    fn new(
        games: &[RommExcludedGame],
        panel: WeakEntity<RommDetailPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.romm.removed.filter_placeholder"))
        });
        let filter_sub = cx.subscribe_in(
            &filter_input,
            window,
            |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter = input.read(cx).value().to_string();
                    this.visible = Rc::new(matching_rows(&this.rows, &this.filter));
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            },
        );
        let rows: Vec<RemovedRow> = games.iter().map(RemovedRow::new).collect();
        let unidentified = rows.iter().filter(|row| !row.identified).count();
        Self {
            visible: Rc::new((0..rows.len()).collect()),
            rows,
            row_sizes: (0, gpui_kit::px(0.), Rc::new(Vec::new())),
            unidentified,
            filter: String::new(),
            restoring: HashSet::new(),
            filter_input,
            scroll: VirtualListScrollHandle::new(),
            panel,
            lang: LanguageStamp::new(),
            _filter_sub: filter_sub,
        }
    }

    fn sizes(&mut self, len: usize, row_h: Pixels) -> Rc<Vec<Size<Pixels>>> {
        if self.row_sizes.0 != len || self.row_sizes.1 != row_h {
            self.row_sizes = (
                len,
                row_h,
                Rc::new((0..len).map(|_| size(gpui_kit::px(0.), row_h)).collect()),
            );
        }
        Rc::clone(&self.row_sizes.2)
    }

    fn render_rows(
        &self,
        visible: &[usize],
        range: Range<usize>,
        row_h: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        range
            .filter_map(|position| {
                let index = *visible.get(position)?;
                let row = self.rows.get(index)?;
                let title = div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .when(row.identified, |d| d.font_semibold())
                    .when(!row.identified, |d| d.text_color(c.muted))
                    .child(row.title.clone());
                let platform = Tag::secondary()
                    .small()
                    .rounded_full()
                    .flex_shrink_0()
                    .max_w(gpui_kit::rems(14.0))
                    .child(div().truncate().child(row.platform.clone()));
                let rom_id = row.rom_id;
                let busy = self.restoring.contains(&rom_id);
                let restore =
                    Button::new(SharedString::from(format!("romm-removed-restore-{rom_id}")))
                        .debug_selector(move || format!("romm-removed-restore-{rom_id}"))
                        .ghost()
                        .small()
                        .rounded_full()
                        .flex_shrink_0()
                        .icon(IconName::RotateCcw)
                        .label(t("manage.romm.removed.restore"))
                        .loading(busy)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.restore_one(rom_id, window, cx);
                        }));
                Some(
                    h_flex()
                        .id(SharedString::from(format!("romm-removed-row-{index}")))
                        .w_full()
                        .h(row_h)
                        .px_3()
                        .gap_3()
                        .items_center()
                        .flex_nowrap()
                        .child(title)
                        .child(platform)
                        .child(restore)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn restore_one(&mut self, rom_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(emu) = crate::emulation_store(cx) else {
            return;
        };
        if !self.restoring.insert(rom_id) {
            return;
        }
        cx.notify();
        let task = irori_ui::run(
            cx,
            async move { emu.restore_romm_excluded_game(rom_id).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.finish_restore(rom_id, result, window, cx);
            }) {
                tracing::debug!("removed-games dialog closed before a restore finished: {err:#}");
            }
        })
        .detach();
    }

    fn finish_restore(
        &mut self,
        rom_id: u64,
        result: anyhow::Result<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restoring.remove(&rom_id);
        let back_now = match result {
            Ok(back_now) => back_now,
            Err(err) => {
                notify_error(t("manage.romm.restore_failed"), &err, window, cx);
                cx.notify();
                return;
            }
        };
        let Some(index) = self.rows.iter().position(|row| row.rom_id == rom_id) else {
            return;
        };
        let row = self.rows.remove(index);
        if !row.identified {
            self.unidentified = self.unidentified.saturating_sub(1);
        }
        self.visible = Rc::new(matching_rows(&self.rows, &self.filter));
        let title = row.title.as_ref();
        let message = if back_now {
            t_args("manage.romm.removed.restored_now", &[("title", title)])
        } else {
            t_args(
                "manage.romm.removed.restored_next_sync",
                &[("title", title)],
            )
        };
        notify_success(message, window, cx);
        // The panel's "Removed games (N)" button reads the new count on render.
        if let Err(err) = self.panel.update(cx, |_, cx| cx.notify()) {
            tracing::debug!("RomM panel closed before a restore finished: {err:#}");
        }
        if self.rows.is_empty() {
            window.close_dialog(cx);
        }
        cx.notify();
    }

    fn restore_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The panel owns the busy flag and the result toast, exactly as the
        // old "Restore hidden" button did.
        if let Err(err) = self
            .panel
            .update(cx, |panel, cx| panel.restore_excluded(window, cx))
        {
            tracing::warn!("RomM panel closed before restoring removed games: {err:#}");
        }
        window.close_dialog(cx);
    }

    fn render_footer(&self, entity: Entity<Self>, cx: &App) -> AnyElement {
        let count = self.rows.len();
        let count_text = if count == 1 {
            t("manage.romm.removed.count_one")
        } else {
            t_args(
                "manage.romm.removed.count_other",
                &[("count", &count.to_string())],
            )
        };
        let close = Button::new("romm-removed-close")
            .ghost()
            .rounded_full()
            .label(t("manage.romm.removed.close"))
            .on_click(|_, window, cx| window.close_dialog(cx));
        let restore_all = Button::new("romm-removed-restore-all")
            .debug_selector(|| "romm-removed-restore-all".into())
            .outline()
            .rounded_full()
            .icon(IconName::RotateCcw)
            .label(t("manage.romm.removed.restore_all"))
            .on_click(move |_, window, cx| {
                entity.update(cx, |this, cx| this.restore_all(window, cx));
            });
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(count_text),
            )
            .child(
                DialogFooter::new()
                    .flex_shrink_0()
                    .child(close)
                    .child(restore_all),
            )
            .into_any_element()
    }
}

impl Render for RemovedGamesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.lang.changed() {
            let placeholder = t("manage.romm.removed.filter_placeholder");
            self.filter_input
                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        }
        let c = UiColors::of(cx);

        let search = capsule_input_shell(cx)
            .w_full()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                Icon::new(IconName::Search)
                    .xsmall()
                    .text_color(c.muted)
                    .flex_shrink_0(),
            )
            .child(
                Input::new(&self.filter_input)
                    .appearance(false)
                    .cleanable(true)
                    .small(),
            );

        let unidentified_hint = match self.unidentified {
            0 => None,
            1 => Some(t("manage.romm.removed.unidentified_hint_one")),
            n => Some(t_args(
                "manage.romm.removed.unidentified_hint_other",
                &[("count", &n.to_string())],
            )),
        };

        let visible = Rc::clone(&self.visible);
        let rem = window.rem_size();
        let row_h = rem * ROW_HEIGHT_REMS;
        let max_list_h = (visible_size(window).height - rem * 18.0)
            .max(rem * 10.0)
            .min(rem * LIST_MAX_REMS);
        // `p_1p5` on the list box adds 0.375 rem above and below the rows.
        let list_h = (row_h * (visible.len().max(1) as f32) + rem * 0.75).min(max_list_h);

        let list: AnyElement = if visible.is_empty() {
            div()
                .w_full()
                .py_8()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(c.muted)
                .child(t("manage.romm.removed.no_match"))
                .into_any_element()
        } else {
            let sizes = self.sizes(visible.len(), row_h);
            v_virtual_list(
                cx.entity(),
                "romm-removed-list",
                sizes,
                move |this, range, _, cx| this.render_rows(&visible, range, row_h, cx),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };

        v_flex()
            .id("romm-removed-dialog")
            .debug_selector(|| "romm-removed-dialog".into())
            .w_full()
            .gap_3()
            .child(search)
            .children(unidentified_hint.map(|hint| div().text_xs().text_color(c.muted).child(hint)))
            .child(
                surface_box(cx)
                    .w_full()
                    .h(list_h)
                    .p_1p5()
                    .overflow_hidden()
                    .child(list),
            )
    }
}

/// Open the removed-games dialog for the games currently excluded from sync.
pub(super) fn open_removed_games_dialog(
    panel: WeakEntity<RommDetailPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(emu) = crate::emulation_store(cx) else {
        return;
    };
    let games = emu.romm_excluded_games();
    let view = cx.new(|cx| RemovedGamesDialog::new(&games, panel, window, cx));
    let body_view = view.clone();
    let footer_view = view;

    let mut spec = ModalShellSpec::new(t("manage.romm.removed.title"), MODAL_WIDTH_REMS);
    spec.icon = Some((IconName::RotateCcw, PillTone::Primary));
    open_modal_shell(
        spec,
        Rc::new(move |_, _| body_view.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            footer_view.read(cx).render_footer(footer_view.clone(), cx)
        })),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, platform: &str) -> RemovedRow {
        RemovedRow {
            rom_id: 1,
            title: title.to_string().into(),
            platform: platform.to_string().into(),
            identified: true,
            search_key: format!("{title} {platform}").to_lowercase(),
        }
    }

    #[test]
    fn search_matches_title_or_platform_ignoring_case() {
        let rows = [
            row("Chrono Trigger", "SNES"),
            row("Golden Sun", "Game Boy Advance"),
        ];
        assert_eq!(matching_rows(&rows, ""), [0, 1]);
        assert_eq!(matching_rows(&rows, "  "), [0, 1]);
        assert_eq!(matching_rows(&rows, "chrono"), [0]);
        assert_eq!(matching_rows(&rows, "BOY ADV"), [1]);
        assert!(matching_rows(&rows, "zelda").is_empty());
    }
}
