//! Which rows the game page's Details show ("Edit rows…"): every kind of
//! row can be left out, for every game at once. The choice is the
//! `iroriUi.hiddenDetailRows` list of row ids; an id a later Irori writes
//! stays in it untouched.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div,
};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

/// A kind of row in the Details panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum DetailRow {
    Developer,
    Publisher,
    Released,
    Genres,
    Platforms,
    Tags,
    SteamTags,
    Playtime,
    LastPlayed,
    FirstPlayed,
    Achievements,
    Account,
    Location,
    Platform,
    Version,
    Language,
    Wine,
    Prefix,
    CloudSaves,
    Offline,
    Launcher,
    HowLongToBeat,
    Steam,
    SteamReception,
    AgeRating,
    Links,
}

impl DetailRow {
    /// Live rows shown inside the `Details` inspector card (dead legacy variants
    /// such as Released/Genres/Platforms/Playtime/Achievements stay in the enum
    /// for saved-config compatibility but are excluded from the picker UI).
    const DETAIL_GROUP: &'static [DetailRow] = &[
        DetailRow::Developer,
        DetailRow::Publisher,
        DetailRow::Tags,
        DetailRow::SteamTags,
        DetailRow::Links,
        DetailRow::LastPlayed,
        DetailRow::FirstPlayed,
        DetailRow::Steam,
        DetailRow::SteamReception,
        DetailRow::AgeRating,
    ];

    /// Live rows controlling the Bento HLTB card and `Installation & setup`.
    fn setup_group() -> Vec<DetailRow> {
        let mut rows = vec![
            DetailRow::HowLongToBeat,
            DetailRow::Location,
            DetailRow::Platform,
            DetailRow::Version,
            DetailRow::Language,
            DetailRow::CloudSaves,
            DetailRow::Offline,
            DetailRow::Account,
            DetailRow::Launcher,
        ];
        if !cfg!(target_os = "windows") {
            rows.push(DetailRow::Wine);
            rows.push(DetailRow::Prefix);
        }
        rows
    }

    /// Every kind, in the panel's order.
    #[cfg(test)]
    pub(crate) const ALL: [DetailRow; 26] = [
        DetailRow::Developer,
        DetailRow::Publisher,
        DetailRow::Released,
        DetailRow::Genres,
        DetailRow::Platforms,
        DetailRow::Tags,
        DetailRow::SteamTags,
        DetailRow::Playtime,
        DetailRow::LastPlayed,
        DetailRow::FirstPlayed,
        DetailRow::Achievements,
        DetailRow::Account,
        DetailRow::Location,
        DetailRow::Platform,
        DetailRow::Version,
        DetailRow::Language,
        DetailRow::Wine,
        DetailRow::Prefix,
        DetailRow::CloudSaves,
        DetailRow::Offline,
        DetailRow::Launcher,
        DetailRow::HowLongToBeat,
        DetailRow::Steam,
        DetailRow::SteamReception,
        DetailRow::AgeRating,
        DetailRow::Links,
    ];

    /// The id kept in `hiddenDetailRows`. Never change one: it is user data.
    pub(crate) fn id(self) -> &'static str {
        match self {
            DetailRow::Developer => "developer",
            DetailRow::Publisher => "publisher",
            DetailRow::Released => "released",
            DetailRow::Genres => "genres",
            DetailRow::Platforms => "platforms",
            DetailRow::Tags => "tags",
            DetailRow::SteamTags => "steam_tags",
            DetailRow::Playtime => "playtime",
            DetailRow::LastPlayed => "last_played",
            DetailRow::FirstPlayed => "first_played",
            DetailRow::Achievements => "achievements",
            DetailRow::Account => "account",
            DetailRow::Location => "location",
            DetailRow::Platform => "platform",
            DetailRow::Version => "version",
            DetailRow::Language => "language",
            DetailRow::Wine => "wine",
            DetailRow::Prefix => "prefix",
            DetailRow::CloudSaves => "cloud_saves",
            DetailRow::Offline => "offline",
            DetailRow::Launcher => "launcher",
            DetailRow::HowLongToBeat => "hltb",
            DetailRow::Steam => "steam",
            DetailRow::SteamReception => "steam_reception",
            DetailRow::AgeRating => "age_rating",
            DetailRow::Links => "links",
        }
    }

    /// Rows surfaced elsewhere (Bento / About) or technical ids kept opt-in so
    /// the Details inspector stays concise by default.
    const fn hidden_by_default(self) -> bool {
        matches!(
            self,
            DetailRow::LastPlayed
                | DetailRow::FirstPlayed
                | DetailRow::Steam
                | DetailRow::SteamReception
                | DetailRow::AgeRating
        )
    }

    /// The row's label, as the panel shows it.
    pub(crate) fn label(self) -> SharedString {
        match self {
            DetailRow::Developer => t("game.details.developer"),
            DetailRow::Publisher => t("game.details.publisher"),
            DetailRow::Released => t("game.details.released"),
            DetailRow::Genres => t("game.details.genres"),
            DetailRow::Platforms => t("game.info.platforms"),
            DetailRow::Tags => t("game.details.tags"),
            DetailRow::SteamTags => t("game.details.steam_tags"),
            DetailRow::Playtime => t("game.info.playtime"),
            DetailRow::LastPlayed => t("game.info.last_played"),
            DetailRow::FirstPlayed => t("game.info.first_played"),
            DetailRow::Achievements => t("game.header.achievements"),
            DetailRow::Account => t("game.info.account"),
            DetailRow::Location => t("game.common.location"),
            DetailRow::Platform => t("game.common.platform"),
            DetailRow::Version => t("game.common.version"),
            DetailRow::Language => t("game.common.language"),
            DetailRow::Wine => "Wine".into(),
            DetailRow::Prefix => t("game.common.prefix"),
            DetailRow::CloudSaves => t("game.info.cloud_saves"),
            DetailRow::Offline => t("game.info.offline_play"),
            DetailRow::Launcher => t("game.info.launcher"),
            DetailRow::HowLongToBeat => "HowLongToBeat".into(),
            DetailRow::Steam => "Steam".into(),
            DetailRow::SteamReception => t("game.reception.title"),
            DetailRow::AgeRating => t("game.age_rating.title"),
            DetailRow::Links => t("game.links.title"),
        }
    }

    /// Whether the panel shows this kind, by the hidden/opt-in ids.
    pub(crate) fn shown_in(self, hidden: &[String]) -> bool {
        if self.hidden_by_default() {
            hidden
                .iter()
                .any(|h| h.strip_prefix('+') == Some(self.id()))
        } else {
            !hidden.iter().any(|h| h == self.id())
        }
    }
}

/// `hidden` with `row` left out (`shown` false) or shown again; other ids,
/// a later Irori's among them, stay as they were.
fn toggled(hidden: &[String], row: DetailRow, shown: bool) -> Vec<String> {
    let mut out: Vec<String> = hidden
        .iter()
        .filter(|h| h.as_str() != row.id() && h.strip_prefix('+') != Some(row.id()))
        .cloned()
        .collect();
    if row.hidden_by_default() {
        if shown {
            out.push(format!("+{}", row.id()));
        }
    } else if !shown {
        out.push(row.id().to_string());
    }
    out
}

/// The hidden ids the settings hold now.
pub(crate) fn hidden(cx: &App) -> Vec<String> {
    models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .hidden_detail_rows
        .clone()
}

/// Open "Edit rows…".
pub fn open_detail_rows_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| DetailRowsDialog { hidden: hidden(cx) });
    let width = window.rem_size() * 29.;
    window.open_dialog(cx, move |d, _, _| {
        d.title(t("game.details.edit_rows_title"))
            .width(width)
            .child(dialog.clone())
    });
}

struct DetailRowsDialog {
    hidden: Vec<String>,
}

impl DetailRowsDialog {
    fn persist(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, hidden) = (backend(cx), self.hidden.clone());
        // The settings file is written off the UI thread.
        let task = irori_ui::run(cx, async move {
            let saver = b.clone();
            b.spawn_blocking(move || {
                saver
                    .settings
                    .update_app(|s| s.ui.hidden_detail_rows = hidden)
            })
            .await
            .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("game.details.rows_failed")),
                        cx,
                    )
                });
            }
        })
        .detach();
    }

    fn set(&mut self, row: DetailRow, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.hidden = toggled(&self.hidden, row, shown);
        cx.notify();
        self.persist(window, cx);
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hidden.clear();
        cx.notify();
        self.persist(window, cx);
    }

    fn render_group(
        &self,
        title: SharedString,
        rows: &[DetailRow],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let (primary, fg, muted, sec) = (
            theme.primary,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary.opacity(0.55),
        );
        let active_bg = primary.opacity(if theme.mode.is_dark() { 0.16 } else { 0.11 });
        let active_border = primary.opacity(0.55);
        let hover = irori_ui::surface::hover_wash(cx);

        let chips = rows.iter().map(|&row| {
            let on = row.shown_in(&self.hidden);
            let label = row.label();
            h_flex()
                .id(SharedString::from(format!("detail-row-{}", row.id())))
                .role(Role::CheckBox)
                .aria_label(label.clone())
                .keyboard_focusable(cx)
                .cursor_pointer()
                .items_center()
                .gap_1p5()
                .px_2p5()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .font_medium()
                .map(|el| {
                    if on {
                        el.bg(active_bg)
                            .border_color(active_border)
                            .text_color(fg)
                            .font_semibold()
                    } else {
                        el.bg(sec)
                            .border_color(hairline)
                            .text_color(muted)
                            .hover(move |s| s.bg(hover).text_color(fg))
                    }
                })
                .children(on.then(|| Icon::new(IconName::Check).xsmall().text_color(primary)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set(row, !on, window, cx);
                }))
        });

        v_flex()
            .w_full()
            .gap_2()
            .child(div().text_xs().font_bold().text_color(muted).child(title))
            .child(h_flex().w_full().flex_wrap().gap_1p5().children(chips))
            .into_any_element()
    }
}

impl Render for DetailRowsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let setup_rows = DetailRow::setup_group();
        let can_reset = !self.hidden.is_empty();
        v_flex()
            .gap_4()
            .child(self.render_group(t("game.info.details"), DetailRow::DETAIL_GROUP, cx))
            .child(self.render_group(t("game.details.group_setup"), &setup_rows, cx))
            .child(
                h_flex()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(h_flex().children(can_reset.then(|| {
                        Button::new("detail-rows-reset")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::RotateCcw)
                            .label(t("game.details.reset_rows"))
                            .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx)))
                    })))
                    .child(
                        Button::new("detail-rows-done")
                            .primary()
                            .small()
                            .rounded_full()
                            .label(t("game.details.done"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_ids_are_unique_and_hiding_keeps_unknown_ids() {
        let mut ids: Vec<&str> = DetailRow::ALL.iter().map(|r| r.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), DetailRow::ALL.len());

        let hidden = vec!["from_a_later_irori".to_string()];
        let hidden = toggled(&hidden, DetailRow::Publisher, false);
        assert!(!DetailRow::Publisher.shown_in(&hidden));
        assert!(!DetailRow::LastPlayed.shown_in(&hidden));
        let hidden = toggled(&hidden, DetailRow::LastPlayed, true);
        assert!(DetailRow::LastPlayed.shown_in(&hidden));
        let hidden = toggled(&hidden, DetailRow::LastPlayed, false);
        assert!(!DetailRow::LastPlayed.shown_in(&hidden));
        assert!(DetailRow::Developer.shown_in(&hidden));
        // Hiding twice keeps one entry; showing again removes it.
        let again = toggled(&hidden, DetailRow::Publisher, false);
        assert_eq!(again, hidden);
        let shown = toggled(&hidden, DetailRow::Publisher, true);
        assert_eq!(shown, ["from_a_later_irori"]);
    }
}
