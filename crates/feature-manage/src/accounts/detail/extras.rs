//! Store-specific settings cards (Epic tools, GOG Galaxy, and Game Jolt).

use gpui_kit::{App, SharedString};
use irori_ui::components::divided_stack;

use super::super::widgets::{card_header, card_title, inner_box, toggle_row};
use super::*;

fn settings_card(
    id: &'static str,
    title: SharedString,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    card(cx)
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .p_4()
        .gap_3()
        .child(card_header(card_title(title, None, cx), None))
        .child(inner_box(cx).flex_none().child(divided_stack(rows, cx)))
        .into_any_element()
}

fn gamejolt_toggle(
    ids: (&'static str, &'static str),
    copy: (SharedString, SharedString),
    checked: bool,
    refresh: bool,
    apply: fn(&mut irori_core::AppSettings, bool),
    cx: &App,
) -> AnyElement {
    toggle_row(
        ids,
        copy,
        checked,
        (false, false),
        Box::new(move |val, _, cx| {
            let on = *val;
            backend_op(cx, move |b| {
                b.settings.update_app(|s| apply(s, on));
                if refresh {
                    let b = b.clone();
                    b.clone().spawn(async move {
                        let _ = b.refresh_store(&Runner::GameJolt, false).await;
                    });
                }
            });
        }),
        cx,
    )
}

impl AccountsView {
    /// Store-specific settings and tool cards shown inside a store's detail page
    /// (Epic EOS overlay + EGL sync; GOG Galaxy Comet + online status).
    pub(super) fn render_store_extras(
        &self,
        runner: Runner,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match runner {
            Runner::Legendary => match (self.eos_overlay.clone(), self.egl_sync.clone()) {
                (Some(eos), Some(egl)) => vec![eos.into_any_element(), egl.into_any_element()],
                _ => Vec::new(),
            },
            Runner::Gog => vec![self.render_gog_settings_card(app, cx)],
            Runner::GameJolt => vec![self.render_gamejolt_settings_card(app, cx)],
            _ => Vec::new(),
        }
    }

    fn render_gog_settings_card(
        &self,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = vec![
            toggle_row(
                ("gog-comet-switch", "gog-comet-tip"),
                (t("manage.gog.comet.label"), t("manage.gog.comet.tip")),
                app.comet_support,
                (false, false),
                Box::new(|val, _, cx| {
                    let on = *val;
                    backend_op(cx, move |b| b.settings.update_app(|s| s.comet_support = on));
                }),
                cx,
            ),
            toggle_row(
                ("gog-presence-switch", "gog-presence-tip"),
                (t("manage.gog.presence.label"), t("manage.gog.presence.tip")),
                !app.disable_gog_presence,
                (false, false),
                Box::new(|val, _, cx| {
                    let disable = !*val;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.disable_gog_presence = disable);
                    });
                }),
                cx,
            ),
        ];
        if cfg!(windows) {
            rows.push(toggle_row(
                ("gog-galaxy-launch-switch", "gog-galaxy-launch-tip"),
                (
                    t("manage.gog.galaxy_launch.label"),
                    t("manage.gog.galaxy_launch.tip"),
                ),
                app.gog_launch_via_galaxy,
                (false, false),
                Box::new(|val, _, cx| {
                    let on = *val;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.gog_launch_via_galaxy = on);
                    });
                }),
                cx,
            ));
        }
        settings_card(
            "store-gog-settings",
            t("manage.gog.section_title"),
            rows,
            cx,
        )
    }

    fn render_gamejolt_settings_card(
        &self,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = vec![
            gamejolt_toggle(
                ("gamejolt-followed-switch", "gamejolt-followed-tip"),
                (
                    t("manage.gamejolt.followed.label"),
                    t("manage.gamejolt.followed.tip"),
                ),
                app.game_jolt_include_followed,
                true,
                |s, on| s.game_jolt_include_followed = on,
                cx,
            ),
            gamejolt_toggle(
                ("gamejolt-playlists-switch", "gamejolt-playlists-tip"),
                (
                    t("manage.gamejolt.playlists.label"),
                    t("manage.gamejolt.playlists.tip"),
                ),
                app.game_jolt_include_playlists,
                true,
                |s, on| s.game_jolt_include_playlists = on,
                cx,
            ),
            gamejolt_toggle(
                ("gamejolt-browser-only-switch", "gamejolt-browser-only-tip"),
                (
                    t("manage.gamejolt.browser_only.label"),
                    t("manage.gamejolt.browser_only.tip"),
                ),
                app.game_jolt_show_browser_only,
                false,
                |s, on| s.game_jolt_show_browser_only = on,
                cx,
            ),
        ];
        settings_card(
            "store-gamejolt-settings",
            t("manage.gamejolt.section_title"),
            rows,
            cx,
        )
    }
}
