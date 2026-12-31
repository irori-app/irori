//! The sandbox card under the primary action, for a game set to run in a
//! bubblewrap sandbox: a shield with what is blocked ("No network · No home
//! folder"), "Running sandboxed" while it plays, and, opened with a click or
//! Enter, what the game can't reach and what it can, with its own home folder
//! one click away.

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, Role, SharedString,
    Styled, div, px,
};
use irori_settings_schema::SandboxSettings;
use irori_ui::i18n::t;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::GamePage;
use super::ui::{trunc_sm, xs};
use crate::ops;

/// The sandbox `id` starts in as its settings stand now (`Default` where
/// the game can't run sandboxed).
pub(super) fn configured(id: &irori_core::GameId, cx: &gpui_kit::App) -> SandboxSettings {
    backend(cx).sandbox_of(id)
}

/// One-off launch parameters for "Run in sandbox": preserves the game's
/// configured sandbox flags when already enabled, or enables isolated home
/// folder sandboxing (`no_home: true`) by default.
pub(super) fn run_sandboxed_params(
    configured: SandboxSettings,
    option: Option<irori_core::LaunchOption>,
) -> irori_services::LaunchParams {
    let sb = if configured.is_enabled() {
        configured
    } else {
        SandboxSettings {
            no_network: false,
            no_home: true,
        }
    };
    irori_services::LaunchParams {
        option,
        sandbox: Some(sb),
        ..Default::default()
    }
}

impl GamePage {
    /// The card, when the game runs or will run sandboxed. A game running
    /// shows the sandbox it was started in, which a settings change only
    /// replaces at the next start.
    pub(super) fn render_sandbox(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let playing = models(cx).statuses.read(cx).is_playing(&self.id);
        let running = playing
            .then(|| backend(cx).running_sandbox(&self.id))
            .flatten();
        let sandbox = running.unwrap_or(self.sandbox);
        if !sandbox.is_enabled() || (playing && running.is_none()) {
            return None;
        }
        let ink = self.ink;
        let c = UiColors::of(cx);
        let (radius_lg, list_hover) = {
            let t = cx.theme();
            (t.radius_lg, t.list_hover)
        };
        let accent = legible(c.success, &[ink.panel], ICON_CONTRAST, cx);
        let title = t(if running.is_some() {
            "game.sandbox.running"
        } else {
            "game.sandbox.title"
        });
        let blocked: Vec<SharedString> = [
            sandbox.no_network.then(|| t("game.sandbox.no_network")),
            sandbox.no_home.then(|| t("game.sandbox.no_home")),
        ]
        .into_iter()
        .flatten()
        .collect();
        let summary = blocked.join(" · ");
        let open = self.sandbox_open;
        let header = h_flex()
            .id("game-sandbox-toggle")
            .role(Role::Button)
            .aria_label(t("game.sandbox.details"))
            .w_full()
            .min_w_0()
            .gap_3()
            .px_3()
            .py_2()
            .rounded(radius_lg)
            .cursor_pointer()
            .keyboard_focusable(cx)
            .hover(move |s| s.bg(list_hover))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sandbox_open = !this.sandbox_open;
                cx.notify();
            }))
            .child(
                Icon::new(IconName::ShieldCheck)
                    .text_color(accent)
                    .flex_shrink_0(),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(trunc_sm(title, ink.text).font_semibold())
                    .child(xs(summary, ink.panel_muted).line_clamp(2)),
            )
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small()
                .text_color(ink.panel_muted)
                .flex_shrink_0(),
            );
        Some(
            super::panel(ink.panel, cx)
                .border_color(c.border)
                .child(header)
                .when(open, |card| {
                    card.child(self.render_sandbox_details(sandbox, cx))
                })
                .into_any_element(),
        )
    }

    fn render_sandbox_details(
        &self,
        sandbox: SandboxSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (ink, c) = (self.ink, UiColors::of(cx));
        let blocked = legible(c.danger, &[ink.panel], ICON_CONTRAST, cx);
        let allowed = legible(c.success, &[ink.panel], ICON_CONTRAST, cx);
        let item = |icon: IconName, color, text: SharedString| {
            h_flex()
                .items_start()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .pt(px(1.))
                        .flex_shrink_0()
                        .child(Icon::new(icon).xsmall().text_color(color)),
                )
                .child(div().flex_1().min_w_0().text_color(ink.text).child(text))
        };
        let mut cant = vec![];
        if sandbox.no_network {
            cant.push(item(
                IconName::WifiOff,
                blocked,
                t("game.sandbox.cant_network"),
            ));
        }
        if sandbox.no_home {
            cant.push(item(IconName::Lock, blocked, t("game.sandbox.cant_home")));
        }
        cant.push(item(IconName::Ban, blocked, t("game.sandbox.cant_session")));
        let mut can = vec![item(
            IconName::FolderOpen,
            allowed,
            t(if cfg!(windows) {
                "game.sandbox.can_game_windows"
            } else {
                "game.sandbox.can_game"
            }),
        )];
        if sandbox.no_home {
            can.push(item(IconName::Folder, allowed, t("game.sandbox.can_home")));
        }
        can.push(item(
            IconName::Monitor,
            allowed,
            t("game.sandbox.can_devices"),
        ));
        // Under Linux X11 every window shares one server, which the game needs
        // to draw at all.
        let x11 = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_none();
        let note = x11.then(|| {
            xs(
                t("game.sandbox.x11"),
                legible(c.warning, &[ink.panel], TEXT_CONTRAST, cx),
            )
        });
        let home = irori_runtime::sandbox::sandbox_home(&self.id);
        let settings_id = self.id.clone();
        v_flex()
            .px_3()
            .pb_3()
            .pt_1()
            .gap_2()
            .child(xs(t("game.sandbox.cant_reach"), ink.panel_muted).font_semibold())
            .children(cant)
            .child(xs(t("game.sandbox.can_reach"), ink.panel_muted).font_semibold())
            .children(can)
            .children(note)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .pt_1()
                    .when(sandbox.no_home, |row| {
                        row.child(
                            Button::new("game-sandbox-home")
                                .small()
                                .ghost()
                                .icon(IconName::FolderOpen)
                                .label(t("game.sandbox.open_home"))
                                .on_click(move |_, window, cx| {
                                    // Made at the first sandboxed start; it
                                    // opens before that too.
                                    let dir = home.clone();
                                    let made = irori_ui::run(cx, {
                                        let dir = dir.clone();
                                        async move { Ok(tokio::fs::create_dir_all(&dir).await?) }
                                    });
                                    window
                                        .spawn(cx, async move |cx| {
                                            let _ = made.await;
                                            let _ = cx.update(|window, cx| {
                                                ops::open_path(dir, window, cx)
                                            });
                                        })
                                        .detach();
                                }),
                        )
                    })
                    .child(
                        Button::new("game-sandbox-settings")
                            .small()
                            .ghost()
                            .icon(IconName::Settings)
                            .label(t("game.sandbox.change"))
                            .on_click(move |_, _, cx| {
                                ops::open_settings(&settings_id, "launch", cx)
                            }),
                    ),
            )
            .into_any_element()
    }
}
