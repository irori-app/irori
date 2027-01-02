//! Ambient brand-tinted Store Hero card with semantic capability capsules and
//! a KPI strip for connected stores.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, div, px, rems,
};
use irori_core::Runner;
use irori_ui::components::{PillTone, pill_div};
use irori_ui::i18n::t;
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::super::model::*;
use super::super::widgets::{SourceHeroSpec, render_source_hero};

pub(super) struct StoreHeroProps {
    pub runner: Runner,
    pub display_name: SharedString,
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

pub(super) fn render_store_hero(
    props: StoreHeroProps,
    recent: Option<&super::super::preview::Session>,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let accent = store_accent(props.runner.clone(), cx);
    let accent_icon = legible(accent, &[c.bg, c.secondary], ICON_CONTRAST, cx);

    let caps = store_capability_tags(props.runner.clone(), cx);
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
        let account_label = if props.accounts_count == 1 {
            t("manage.accounts.kpi.account")
        } else {
            t("manage.accounts.kpi.accounts")
        };
        let accounts_val: SharedString = if props.accounts_count > 0 {
            props.accounts_count.to_string().into()
        } else if props.runner.has_optional_account() {
            t("manage.accounts.state.local")
        } else {
            "0".into()
        };
        let mut cells = vec![(
            props.games.to_string().into(),
            t("manage.accounts.kpi.games"),
        )];
        if !props.runner.is_read_only() {
            cells.push((
                props.installed.to_string().into(),
                t("manage.accounts.kpi.installed"),
            ));
        }
        cells.push((accounts_val, account_label));
        cells.push((priority_val, t("manage.accounts.kpi.priority")));
        cells
    });

    let mut actions = Vec::new();
    actions.extend(props.sync_action);
    actions.extend(props.open_store);
    actions.push(props.primary_cta);
    actions.extend(props.turn_off);

    let runner = props.runner;
    let icon = store_icon_for(&runner, cx);
    let (backdrop, caption) = activity_layers(store_icon_for(&runner, cx), accent, recent, cx);
    let experimental_pill = (runner == Runner::BattleNet).then(|| {
        pill_div(
            t("manage.accounts.badge.experimental"),
            PillTone::Warning,
            None,
            false,
            cx,
        )
        .debug_selector(|| "store-hero-experimental-battlenet".into())
    });
    render_source_hero(
        SourceHeroSpec {
            id: format!("store-detail-hero-{}", runner.id()).into(),
            debug_id: format!("store-detail-{}", runner.id()).into(),
            icon,
            title: props.display_name,
            accent,
            is_connected: props.is_connected,
            state_pill: h_flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .when(props.steam_connected, |d| {
                    d.debug_selector(|| "store-connected-steam".into())
                })
                .child(props.state_pill)
                .children(experimental_pill)
                .into_any_element(),
            tip_id: Some(format!("store-blurb-{}", runner.id()).into()),
            blurb: props.blurb,
            actions,
            backdrop,
            caption,
            caps_row,
            kpi_cells,
        },
        cx,
    )
}

fn store_capability_tags(runner: Runner, cx: &App) -> Vec<(IconName, SharedString)> {
    match runner {
        Runner::Extension(_) => {
            let mut tags = vec![(IconName::Puzzle, t("manage.accounts.cap.extension"))];
            if let Some(desc) = irori_ui::backend(cx).stores_registry().descriptor(&runner) {
                if desc.capabilities.multi_account {
                    tags.push((IconName::Users, t("manage.accounts.cap.multi_account")));
                }
                if desc.capabilities.manages_installs {
                    tags.push((IconName::Download, t("manage.accounts.cap.installers")));
                }
                if desc.capabilities.read_only {
                    tags.push((IconName::Eye, t("manage.accounts.cap.read_only")));
                }
            }
            tags
        }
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
        Runner::BattleNet => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (
                IconName::Download,
                t("manage.accounts.cap.direct_downloads"),
            ),
            (IconName::Globe, t("manage.accounts.cap.regions")),
        ],
        _ => Vec::new(),
    }
}

/// Keep the selected store's identity even when no image has been cached.
/// The session caption is independent of image availability.
pub(crate) fn activity_layers(
    icon: Icon,
    accent: gpui_kit::Hsla,
    recent: Option<&super::super::preview::Session>,
    cx: &mut App,
) -> (Option<AnyElement>, Option<AnyElement>) {
    use crate::common::{plain_tooltip, scrim_overlay};
    use crate::format::{format_about_playtime, format_last_played};
    use gpui_kit::StatefulInteractiveElement as _;
    use gpui_kit::component::v_flex;
    use irori_ui::components::art_img;
    let c = UiColors::of(cx);
    // Match `render_source_hero`'s `rounded(radius_lg)` + `border_1()`: GPUI's
    // `overflow_hidden()` clips to a rectangle, so image and scrim layers must
    // carry the inner corner radius themselves.
    let art_radius = (cx.theme().radius_lg - px(1.)).max(px(0.));
    let img = recent
        .and_then(|s| s.game.hero_art())
        .filter(|u| !u.trim().is_empty())
        .and_then(|u| art_img(u, 960, false, cx));
    let backdrop = if let Some(img) = img {
        div()
            .absolute()
            .inset_0()
            .rounded(art_radius)
            .overflow_hidden()
            .debug_selector(|| "store-recent-art".into())
            .child(
                img.absolute()
                    .inset_0()
                    .size_full()
                    .rounded(art_radius)
                    .object_fit(ObjectFit::Cover)
                    .debug_selector(|| "store-recent-art-img".into()),
            )
            .child(
                scrim_overlay(90., c.bg.opacity(0.99), c.bg.opacity(0.12), 0.94)
                    .rounded(art_radius),
            )
            .child(
                scrim_overlay(0., c.bg.opacity(0.86), c.bg.opacity(0.), 0.56).rounded(art_radius),
            )
    } else {
        div()
            .absolute()
            .inset_0()
            .rounded(art_radius)
            .overflow_hidden()
            .debug_selector(|| "store-brand-art".into())
            .child(
                div()
                    .absolute()
                    .right_8()
                    .top_0()
                    .child(icon.size(rems(12.)).text_color(accent.opacity(0.1))),
            )
    };
    let caption = recent.map(|session| {
        let raw = chrono::DateTime::from_timestamp(session.timestamp, 0)
            .map(|ts| ts.to_rfc3339())
            .unwrap_or_default();
        let when = format_last_played(&raw, chrono::Utc::now().timestamp().unsigned_abs());
        let duration = if session.minutes > 0 {
            format!("  ·  {}", format_about_playtime(session.minutes))
        } else {
            String::new()
        };
        let meta = format!("{} · {when}{duration}", t("manage.accounts.last_played"));
        let details: SharedString = format!("{}\n{meta}", session.game.title).into();
        // Reserve space for both lines even when the title is only a few characters.
        v_flex()
            .id("store-recent-session")
            .debug_selector(|| "store-recent-session".into())
            .tooltip(move |window, cx| plain_tooltip(details.clone(), window, cx))
            .w(rems(21.))
            .max_w_full()
            .flex_shrink_0()
            .text_right()
            .gap_1()
            .rounded_lg()
            .px_3()
            .py_2()
            .bg(c.bg.opacity(0.78))
            .child(
                div()
                    .w_full()
                    .text_lg()
                    .font_bold()
                    .truncate()
                    .child(session.game.title.clone()),
            )
            .child(div().w_full().text_sm().truncate().child(meta))
            .into_any_element()
    });
    (Some(backdrop.into_any_element()), caption)
}
