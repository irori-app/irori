//! Ambient brand-tinted Store Hero card with semantic capability capsules and
//! a 4-cell KPI strip for connected stores.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_core::Runner;
use irori_ui::i18n::t;
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::super::model::*;
use super::super::widgets::{SourceHeroSpec, render_source_hero};

pub(super) struct StoreHeroProps {
    pub runner: Runner,
    pub is_connected: bool,
    pub steam_connected: bool,
    pub state_pill: gpui_kit::Div,
    pub blurb: SharedString,
    pub sync_action: Option<AnyElement>,
    pub open_store: Option<AnyElement>,
    pub primary_cta: AnyElement,
    pub turn_off: Option<AnyElement>,
    pub games: usize,
    pub installed: usize,
    pub accounts_count: usize,
    pub priority_rank: Option<usize>,
}

pub(super) fn render_store_hero(props: StoreHeroProps, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let accent = store_accent(props.runner, cx);
    let accent_icon = legible(accent, &[c.bg, c.secondary], ICON_CONTRAST, cx);

    let caps = store_capability_tags(props.runner);
    let caps_row = (!caps.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(caps.into_iter().map(|(icon, label)| {
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(c.bg.opacity(0.55))
                    .border_1()
                    .border_color(c.hairline)
                    .text_xs()
                    .font_medium()
                    .text_color(c.muted)
                    .child(Icon::new(icon).xsmall().text_color(accent_icon))
                    .child(label)
            }))
            .into_any_element()
    });

    let kpi_cells = props.is_connected.then(|| {
        let priority_val: SharedString = props
            .priority_rank
            .map(|ix| format!("#{}", ix + 1).into())
            .unwrap_or_else(|| "-".into());
        let accounts_val: SharedString = if props.accounts_count > 0 {
            props.accounts_count.to_string().into()
        } else if props.runner == Runner::Steam {
            t("manage.accounts.state.local")
        } else {
            "0".into()
        };
        [
            (
                props.games.to_string().into(),
                t("manage.accounts.kpi.games"),
            ),
            (
                props.installed.to_string().into(),
                t("manage.accounts.kpi.installed"),
            ),
            (accounts_val, t("manage.accounts.kpi.accounts")),
            (priority_val, t("manage.accounts.kpi.priority")),
        ]
    });

    let mut actions = Vec::new();
    actions.extend(props.sync_action);
    actions.extend(props.open_store);
    actions.push(props.primary_cta);
    actions.extend(props.turn_off);

    let runner = props.runner;
    render_source_hero(
        SourceHeroSpec {
            id: format!("store-detail-hero-{}", runner.id()).into(),
            debug_id: format!("store-detail-{}", runner.id()).into(),
            icon: store_icon(runner),
            title: runner.store_name().into(),
            accent,
            is_connected: props.is_connected,
            state_pill: div()
                .when(props.steam_connected, |d| {
                    d.debug_selector(|| "store-connected-steam".into())
                })
                .child(props.state_pill)
                .into_any_element(),
            tip_id: format!("store-blurb-{}", runner.id()).into(),
            blurb: props.blurb,
            actions,
            caps_row,
            kpi_cells,
        },
        cx,
    )
}

fn store_capability_tags(runner: Runner) -> Vec<(IconName, SharedString)> {
    match runner {
        Runner::Steam => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Clock, t("manage.accounts.cap.playtime")),
            (IconName::Cloud, t("manage.accounts.cap.cloud_saves")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Heart, t("manage.accounts.cap.friends")),
            (IconName::Wrench, t("manage.accounts.cap.workshop")),
        ],
        Runner::Legendary => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Cloud, t("manage.accounts.cap.cloud_saves")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Layers, t("manage.accounts.cap.epic_overlay")),
        ],
        Runner::Gog => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::ShieldCheck, t("manage.accounts.cap.drm_free")),
            (IconName::Cloud, t("manage.accounts.cap.cloud_saves")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
        ],
        Runner::Xbox => vec![
            (IconName::Gamepad2, t("manage.accounts.cap.game_pass")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Heart, t("manage.accounts.cap.friends")),
            (IconName::WifiOff, t("manage.accounts.cap.pc_offline")),
        ],
        Runner::Nile => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Sparkles, t("manage.accounts.cap.prime_gaming")),
        ],
        Runner::Itch => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Sparkles, t("manage.accounts.cap.indies")),
            (IconName::Download, t("manage.accounts.cap.installers")),
        ],
        Runner::GameJolt => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Sparkles, t("manage.accounts.cap.indies")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Download, t("manage.accounts.cap.installers")),
        ],
        Runner::Zoom => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::ShieldCheck, t("manage.accounts.cap.drm_free")),
            (IconName::Package, t("manage.accounts.cap.classics")),
        ],
        Runner::Psn => vec![
            (IconName::Eye, t("manage.accounts.cap.read_only")),
            (IconName::Gamepad2, t("manage.accounts.cap.ps_consoles")),
            (IconName::Clock, t("manage.accounts.cap.playtime")),
        ],
        _ => Vec::new(),
    }
}
