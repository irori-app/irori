//! "Found on this computer": what the empty library shows instead of a bare
//! message. Steam with its state and the one action that state needs, the
//! emulators installed and the usual ROM folders found, the other
//! launchers Irori imports from, and the stores to log in to. Looking reads
//! the disk, so it runs off the UI thread when the view opens; nothing is
//! added or imported until the user clicks.
//!
//! The library draws it through `irori_ui::hooks::found_sources`, since
//! the library doesn't depend on the management screens.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::{BrandMark, StoreLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, models, navigate};

use super::launchers::{self, ImportOutcome, Imports, Launcher, import_status};
use crate::accounts::{StoreCard, set_store_enabled, store_cards, store_icon};
use crate::common::{PILL, backend_op};
use crate::login::open_login_dialog;

/// What Steam needs, as the empty library tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SteamRow {
    /// Local Steam detection is turned off and no Steam account is signed in.
    Disconnected,
    /// Steam isn't on this computer.
    NotFound,
    /// Signed in to Irori: the whole library comes from the account.
    SignedIn(String),
    /// Steam is here and nothing reads its whole library yet: sign in, or
    /// (`client`) read it from the client.
    Local { client: bool },
}

/// Steam's row from the Steam store's state and the account.
pub(crate) fn steam_row(
    local_enabled: bool,
    found: bool,
    user: Option<&str>,
    suggest_client: bool,
) -> SteamRow {
    match user {
        Some(user) => SteamRow::SignedIn(user.to_string()),
        None if !local_enabled => SteamRow::Disconnected,
        None if !found => SteamRow::NotFound,
        None => SteamRow::Local {
            client: suggest_client,
        },
    }
}

/// The stores to offer a login for: account stores (including opt-in Xbox and
/// PlayStation) not yet signed in. Steam has a dedicated top row.
pub(crate) fn stores_to_log_in(cards: &[StoreCard]) -> Vec<(Runner, bool)> {
    let mut ordered = Vec::new();
    for runner in [
        Runner::Legendary,
        Runner::Gog,
        Runner::Xbox,
        Runner::Nile,
        Runner::Zoom,
        Runner::Itch,
        Runner::Psn,
    ] {
        if let Some(card) = cards
            .iter()
            .find(|c| c.runner == runner && !c.local && c.user.is_none())
        {
            ordered.push((runner, card.disabled));
        }
    }
    ordered
}

/// What the background look found.
struct Looked {
    /// Systems with ROMs not yet in the library.
    rom_systems: usize,
    /// Emulators installed.
    engines: usize,
}

/// The view the empty library shows.
pub struct FoundSourcesView {
    looked: Option<Looked>,
    launchers: Imports,
    _subscriptions: Vec<Subscription>,
}

/// Make the view for the library's empty state.
pub fn found_sources_view(window: &mut Window, cx: &mut App) -> AnyView {
    crate::i18n::register();
    cx.new(|cx| FoundSourcesView::new(window, cx)).into()
}

impl FoundSourcesView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let b = irori_ui::backend(cx);
        let look = irori_ui::run(cx, async move {
            let statuses = b.engine_statuses().await;
            let (_, plan) = b.rom_sources().await;
            Ok(Looked {
                rom_systems: plan.add.len(),
                engines: statuses.iter().filter(|s| s.is_installed()).count(),
            })
        });
        let found = launchers::detect_in_background(cx);
        cx.spawn_in(window, async move |this, cx| {
            let looked = look.await.ok();
            let found = found.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.looked = looked.or(Some(Looked {
                    rom_systems: 0,
                    engines: 0,
                }));
                this.launchers = Imports::new(&found);
                cx.notify();
            });
        })
        .detach();
        Self {
            looked: None,
            launchers: Imports::default(),
            _subscriptions: vec![
                cx.observe(&m.accounts, |_, _, cx| cx.notify()),
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
            ],
        }
    }

    fn run_import(&mut self, launcher: Launcher, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.launchers.start(launcher, cx) else {
            return;
        };
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Ok(outcome) = &result {
                    irori_ui::models::refresh_library(false, cx);
                    if let ImportOutcome::Launcher(summary) = outcome {
                        irori_ui::lutris_summary::open_lutris_summary(summary.clone(), window, cx);
                    }
                }
                this.launchers.finish(launcher, result);
                cx.notify();
            });
        })
        .detach();
    }

    fn row(
        &self,
        id: &'static str,
        icon: impl Into<Icon>,
        title: SharedString,
        detail: Option<SharedString>,
        action: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        h_flex()
            .id(id)
            .w_full()
            .px_4()
            .py_3p5()
            .gap_3()
            .items_center()
            .child(
                div()
                    .w_8()
                    .h_8()
                    .rounded(theme.radius)
                    .bg(theme.background)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(icon.into().small().text_color(muted)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().font_semibold().child(title))
                    .when_some(detail, |col, text| {
                        col.child(div().text_xs().text_color(muted).child(text))
                    }),
            )
            .when_some(action, |d, a| d.child(div().flex_shrink_0().child(a)))
            .into_any_element()
    }

    fn render_steam(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = crate::steam_client_library_state(cx)?;
        let steam_local = models(cx).settings.read(cx).app.steam_local;
        let accounts = models(cx).accounts.read(cx);
        let user = accounts
            .accounts(Runner::Steam)
            .iter()
            .find(|a| a.signed_in)
            .map(|a| {
                let name = a.display_name.trim();
                if name.is_empty() {
                    t("manage.accounts.signed_in").to_string()
                } else {
                    name.to_string()
                }
            });
        let online = accounts.online;
        let row = steam_row(
            steam_local,
            state.steam_found,
            user.as_deref(),
            state.suggest(),
        );
        let (detail, action): (Option<SharedString>, Option<AnyElement>) = match row {
            SteamRow::Disconnected => (
                Some(t("manage.found.steam.disconnected")),
                Some(
                    Button::new("found-steam-connect")
                        .debug_selector(|| "found-steam-connect".into())
                        .small()
                        .primary()
                        .rounded(PILL)
                        .label(t("manage.accounts.connect"))
                        .on_click(|_, window, cx| crate::open_steam_library_dialog(window, cx))
                        .into_any_element(),
                ),
            ),
            SteamRow::NotFound => (Some(t("manage.found.steam.not_found")), None),
            SteamRow::SignedIn(user) => (
                Some(t_args("manage.found.steam.signed_in", &[("user", &user)])),
                None,
            ),
            SteamRow::Local { client } => (
                Some(t("manage.found.steam.local")),
                Some(
                    if client {
                        Button::new("found-steam-client")
                            .small()
                            .outline()
                            .rounded(PILL)
                            .label(t("manage.found.steam.read_client"))
                            .on_click(|_, window, cx| crate::open_steam_library_dialog(window, cx))
                    } else {
                        Button::new("found-steam-sign-in")
                            .debug_selector(|| "found-steam-sign-in".into())
                            .small()
                            .primary()
                            .rounded(PILL)
                            .icon(IconName::LogIn)
                            .label(t("manage.accounts.connect"))
                            .disabled(!online)
                            .on_click(|_, window, cx| open_login_dialog(Runner::Steam, window, cx))
                    }
                    .into_any_element(),
                ),
            ),
        };
        Some(self.row(
            "found-steam",
            store_icon(Runner::Steam),
            "Steam".into(),
            detail,
            action,
            cx,
        ))
    }

    fn render_emulation(&self, cx: &App) -> AnyElement {
        let Some(looked) = &self.looked else {
            return self.row(
                "found-emulation",
                IconName::Joystick,
                t("manage.found.emulation.title"),
                Some(t("manage.rom_sources.looking")),
                Some(Spinner::new().small().into_any_element()),
                cx,
            );
        };
        let mut detail = Vec::new();
        match looked.engines {
            0 => {}
            1 => detail.push(t("manage.found.emulation.engines_one")),
            n => detail.push(t_args(
                "manage.found.emulation.engines_other",
                &[("count", &n.to_string())],
            )),
        }
        match looked.rom_systems {
            0 => detail.push(t("manage.found.emulation.no_roms")),
            1 => detail.push(t("manage.rom_sources.found_one")),
            n => detail.push(t_args(
                "manage.rom_sources.found_other",
                &[("count", &n.to_string())],
            )),
        }
        let action = if looked.rom_systems > 0 {
            Button::new("found-roms")
                .small()
                .primary()
                .rounded(PILL)
                .label(t("manage.rom_sources.review"))
                .on_click(|_, window, cx| crate::emulators::open_rom_sources_dialog(window, cx))
        } else {
            Button::new("found-emulation-setup")
                .small()
                .outline()
                .rounded(PILL)
                .label(t("manage.found.emulation.set_up"))
                .on_click(|_, window, cx| crate::open_emulation_setup(window, cx))
        };
        self.row(
            "found-emulation",
            IconName::Joystick,
            t("manage.found.emulation.title"),
            Some(
                detail
                    .iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
                    .join(" · ")
                    .into(),
            ),
            Some(action.into_any_element()),
            cx,
        )
    }

    fn render_stores(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let stores = stores_to_log_in(&store_cards(cx));
        if stores.is_empty() {
            return None;
        }
        let online = models(cx).accounts.read(cx).online;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let buttons = h_flex()
            .gap_1p5()
            .flex_wrap()
            .children(stores.into_iter().map(|(runner, disabled)| {
                let btn = Button::new(SharedString::from(format!("found-login-{}", runner.id())))
                    .small()
                    .outline()
                    .rounded(PILL)
                    .icon(store_icon(runner))
                    .label(runner.store_name())
                    .disabled(!online)
                    .on_click(move |_, window, cx| {
                        if disabled {
                            backend_op(cx, move |b| {
                                b.settings
                                    .update_app(|s| set_store_enabled(s, runner, true));
                            });
                        }
                        open_login_dialog(runner, window, cx);
                    });
                if disabled {
                    div().opacity(0.75).child(btn).into_any_element()
                } else {
                    btn.into_any_element()
                }
            }));
        Some(
            v_flex()
                .id("found-stores")
                .w_full()
                .px_4()
                .py_3p5()
                .gap_2p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w_8()
                                .h_8()
                                .rounded(theme.radius)
                                .bg(theme.background)
                                .border_1()
                                .border_color(irori_ui::surface::hairline_color(cx))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(Icon::new(IconName::Store).small().text_color(muted)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("manage.found.stores.title")),
                                )
                                .when(!online, |col| {
                                    col.child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(t("manage.onboarding.stores.offline")),
                                    )
                                }),
                        ),
                )
                .child(div().pl(rems(2.75)).child(buttons))
                .into_any_element(),
        )
    }

    fn render_pc_launchers(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let buttons = h_flex().gap_1p5().flex_wrap().children(
            irori_launchers::LauncherKind::ALL.into_iter().map(|kind| {
                let icon = StoreLogo::of_launcher(kind.id())
                    .map(StoreLogo::icon)
                    .unwrap_or_else(|| Icon::new(IconName::Rocket));
                Button::new(SharedString::from(format!("found-launcher-{}", kind.id())))
                    .small()
                    .outline()
                    .rounded(PILL)
                    .icon(icon)
                    .label(kind.display_name())
                    .on_click(move |_, _, cx| {
                        crate::stores::request_store_launcher(kind, cx);
                        navigate(Route::Stores, cx);
                    })
            }),
        );
        v_flex()
            .id("found-pc-launchers")
            .w_full()
            .px_4()
            .py_3p5()
            .gap_2p5()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w_8()
                            .h_8()
                            .rounded(theme.radius)
                            .bg(theme.background)
                            .border_1()
                            .border_color(irori_ui::surface::hairline_color(cx))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(IconName::Monitor).small().text_color(muted)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.accounts.section.wine_launchers")),
                    ),
            )
            .child(div().pl(rems(2.75)).child(buttons))
            .into_any_element()
    }

    fn render_launchers(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let entries = self.launchers.entries.clone();
        entries
            .into_iter()
            .map(|(launcher, state)| {
                let view = cx.entity().downgrade();
                let action = import_status(
                    launcher,
                    &state,
                    move |window, cx| {
                        let _ = view.update(cx, |this, cx| this.run_import(launcher, window, cx));
                    },
                    cx,
                );
                self.row(
                    "found-importer",
                    launcher.icon(),
                    launcher.name().into(),
                    Some(launcher.description()),
                    Some(action),
                    cx,
                )
            })
            .collect()
    }
}

impl Render for FoundSourcesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(steam) = self.render_steam(cx) {
            rows.push(steam);
        }
        if let Some(stores) = self.render_stores(cx) {
            rows.push(stores);
        }
        rows.push(self.render_pc_launchers(cx));
        rows.push(self.render_emulation(cx));
        rows.extend(self.render_launchers(cx));

        let theme = cx.theme();
        let radius_lg = theme.radius_lg;
        let secondary = theme.secondary;
        let hairline = irori_ui::surface::hairline_color(cx);

        let mut list = v_flex()
            .w_full()
            .overflow_hidden()
            .rounded(radius_lg)
            .border_1()
            .border_color(hairline)
            .bg(secondary);
        for (idx, row) in rows.into_iter().enumerate() {
            if idx > 0 {
                list = list.child(irori_ui::surface::hairline(cx));
            }
            list = list.child(row);
        }

        let signed_in = models(cx).accounts.read(cx).any_logged_in();
        v_flex()
            .w_full()
            .max_w(rems(34.))
            .items_center()
            .gap_5()
            .child(
                v_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(rems(3.25))
                            .h(rems(3.25))
                            .rounded_full()
                            .bg(theme.secondary)
                            .border_1()
                            .border_color(hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(BrandMark::new(rems(1.7))),
                    )
                    .child(div().text_xl().font_bold().child(t("manage.found.title")))
                    .when(signed_in, |col| {
                        col.child(
                            Tag::secondary()
                                .xsmall()
                                .child(t("manage.found.loading_hint")),
                        )
                    }),
            )
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_says_the_one_thing_it_needs() {
        assert_eq!(steam_row(false, true, None, true), SteamRow::Disconnected);
        assert_eq!(steam_row(true, false, None, false), SteamRow::NotFound);
        assert_eq!(
            steam_row(true, true, None, true),
            SteamRow::Local { client: true }
        );
        assert_eq!(
            steam_row(true, true, Some("gaben"), true),
            SteamRow::SignedIn("gaben".into())
        );
        // A signed-in account counts even where local detection is off or the
        // folder isn't found (another Steam install).
        assert_eq!(
            steam_row(false, false, Some("gaben"), false),
            SteamRow::SignedIn("gaben".into())
        );
    }

    fn card(runner: Runner) -> StoreCard {
        StoreCard {
            runner,
            user: None,
            games: 0,
            installed: 0,
            disabled: false,
            steam_local: true,
            expired: None,
            local: false,
            accounts: Vec::new(),
            can_add: false,
            steam_client: None,
            steam_hidden: None,
            steam_hidden_chip: None,
            steam_waiting: None,
            xbox_live_connected: false,
        }
    }

    #[test]
    fn signed_out_stores_include_opt_in_in_display_order() {
        let mut gog = card(Runner::Gog);
        gog.user = Some("me".into());
        let mut zoom = card(Runner::Zoom);
        zoom.disabled = true;
        let cards = [
            card(Runner::Legendary),
            gog,
            card(Runner::Nile),
            zoom,
            card(Runner::Steam),
        ];
        assert_eq!(
            stores_to_log_in(&cards),
            [
                (Runner::Legendary, false),
                (Runner::Nile, false),
                (Runner::Zoom, true),
            ]
        );
    }
}
