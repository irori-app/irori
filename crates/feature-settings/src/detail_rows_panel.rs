//! Settings -> Appearance -> Game page panel for editing global default
//! Details rows (`iroriUi.hiddenDetailRows`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window,
};
use irori_settings_schema::{DetailRow, settings::toggled_detail_rows};
use irori_ui::components::{CapsuleBtn, DetailChipItem, detail_row_chip_group, label_with_tooltip};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

fn row_label(row: DetailRow) -> SharedString {
    match row {
        DetailRow::Developer => t("settings.detail_rows.developer"),
        DetailRow::Publisher => t("settings.detail_rows.publisher"),
        DetailRow::Series => t("settings.detail_rows.series"),
        DetailRow::Themes => t("settings.detail_rows.themes"),
        DetailRow::Tags => t("settings.detail_rows.tags"),
        DetailRow::SteamTags => t("settings.detail_rows.steam_tags"),
        DetailRow::LastPlayed => t("settings.detail_rows.last_played"),
        DetailRow::FirstPlayed => t("settings.detail_rows.first_played"),
        DetailRow::Account => t("settings.detail_rows.account"),
        DetailRow::Location => t("settings.detail_rows.location"),
        DetailRow::Platform => t("settings.detail_rows.platform"),
        DetailRow::Version => t("settings.detail_rows.version"),
        DetailRow::Language => t("settings.detail_rows.language"),
        DetailRow::Wine => "Wine".into(),
        DetailRow::Prefix => t("settings.detail_rows.prefix"),
        DetailRow::CloudSaves => t("settings.detail_rows.cloud_saves"),
        DetailRow::Offline => t("settings.detail_rows.offline_play"),
        DetailRow::Launcher => t("settings.detail_rows.launcher"),
        DetailRow::HowLongToBeat => "HowLongToBeat".into(),
        DetailRow::Steam => "Steam".into(),
        DetailRow::SteamReception => t("settings.detail_rows.steam_reception"),
        DetailRow::AgeRating => t("settings.detail_rows.age_rating"),
        DetailRow::Links => t("settings.detail_rows.links"),
    }
}

/// Inline toggle-chip panel controlling which Details and Installation & setup
/// rows appear by default on every game page.
pub(crate) struct DefaultDetailRowsPanel {
    _sub: Subscription,
}

impl DefaultDetailRowsPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            _sub: cx.observe(&settings, |_, _, cx| cx.notify()),
        }
    }

    fn persist(next: Vec<String>, cx: &mut gpui_kit::App) {
        let b = backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            let saver = b.clone();
            if let Err(e) = b
                .spawn_blocking(move || {
                    saver
                        .settings
                        .update_app(|s| s.ui.hidden_detail_rows = next);
                })
                .await
            {
                tracing::warn!("saving default detail rows failed: {e:#}");
            }
        })
        .detach();
    }

    fn render_group(
        title: SharedString,
        rows: &[DetailRow],
        hidden: &[String],
        cx: &gpui_kit::App,
    ) -> AnyElement {
        let items = rows
            .iter()
            .map(|&row| {
                let on = row.shown_in(hidden);
                let current = hidden.to_vec();
                DetailChipItem {
                    id: SharedString::from(format!("settings-detail-row-{}", row.id())),
                    label: row_label(row),
                    active: on,
                    on_click: Box::new(move |_, _, cx| {
                        let next = toggled_detail_rows(&current, row, !on);
                        Self::persist(next, cx);
                    }),
                }
            })
            .collect();
        detail_row_chip_group(Some(title), items, cx)
    }
}

impl Render for DefaultDetailRowsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hidden = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .hidden_detail_rows
            .clone();
        let setup_rows = DetailRow::setup_group();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(label_with_tooltip(
                t("settings.field.panel_default_detail_rows.label"),
                Some((
                    SharedString::new_static("panel.default-detail-rows"),
                    t("settings.field.panel_default_detail_rows.tip"),
                )),
                cx,
            ))
            .children((!hidden.is_empty()).then(|| CapsuleBtn {
                icon: Some(IconName::RotateCcw),
                on_click: Some(Box::new(|_, _, cx| Self::persist(Vec::new(), cx))),
                ..CapsuleBtn::ghost("default-detail-rows-reset", t("settings.detail_rows.reset"))
            }));

        v_flex()
            .id("panel-default-detail-rows")
            .debug_selector(|| "panel-default-detail-rows".into())
            .w_full()
            .gap_3()
            .child(header)
            .child(Self::render_group(
                t("settings.detail_rows.group_details"),
                DetailRow::DETAIL_GROUP,
                &hidden,
                cx,
            ))
            .child(Self::render_group(
                t("settings.detail_rows.group_setup"),
                &setup_rows,
                &hidden,
                cx,
            ))
    }
}
