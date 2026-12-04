//! "Store priority" panel of General -> Library (`iroriUi.storePriority`):
//! compact reorderable list choosing which store wins when an uninstalled,
//! unplayed game is owned in more than one store. Shows connected/enabled
//! stores by default, with progressive disclosure to reveal the rest.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, div,
};
use irori_core::{AppSettings, Runner};
use irori_ui::i18n::{t, t_args};
use irori_ui::models::AccountsModel;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

/// Whether `runner` participates in multi-store copy grouping priority.
pub(crate) fn supports_store_priority(runner: Runner) -> bool {
    !matches!(runner, Runner::Sideload | Runner::Emulation)
}

/// Brand mark for `runner` where Irori has one, else a fallback icon.
fn store_icon(runner: Runner) -> Icon {
    irori_ui::components::runner_icon(
        runner,
        match runner {
            Runner::Legendary => IconName::Gamepad2,
            Runner::Gog => IconName::Store,
            Runner::Nile => IconName::ShoppingBag,
            Runner::Zoom => IconName::Package,
            Runner::Itch => IconName::Gem,
            Runner::Xbox => IconName::GamepadDirectional,
            Runner::Steam => IconName::Joystick,
            Runner::Sideload => IconName::FolderOpen,
            Runner::Emulation => IconName::Gamepad,
            Runner::Launchers => IconName::Rocket,
            Runner::Recomp => IconName::Cpu,
        },
    )
}

/// Whether `runner` is connected or actively enabled for this user.
fn is_store_active(
    runner: Runner,
    app: &AppSettings,
    accounts: &AccountsModel,
    runners_with_games: &HashSet<Runner>,
) -> bool {
    let has_games = runners_with_games.contains(&runner);
    let signed_in_or_expired = accounts.user(runner).is_some()
        || accounts.accounts(runner).iter().any(|a| a.signed_in)
        || accounts.login_expired(runner).is_some();
    match runner {
        Runner::Legendary | Runner::Gog | Runner::Nile => signed_in_or_expired || has_games,
        Runner::Zoom => app.zoom_platform && (signed_in_or_expired || has_games),
        Runner::Itch => app.itch_io && (signed_in_or_expired || has_games),
        Runner::Xbox => app.xbox && (signed_in_or_expired || has_games),
        Runner::Steam => {
            (app.steam_local && accounts.user(Runner::Steam).is_some())
                || accounts.accounts(Runner::Steam).iter().any(|a| a.signed_in)
                || accounts.login_expired(Runner::Steam).is_some()
                || has_games
        }
        Runner::Launchers => app.third_party_launchers || has_games,
        Runner::Recomp => app.recomps && has_games,
        Runner::Sideload | Runner::Emulation => false,
    }
}

/// Reorder `full` after moving `visible[ix]` by `delta` (`-1` up, `+1` down).
///
/// Places the updated `visible` slice first so moving a connected store to row 1
/// makes it index 0 (and thus the synced `primary_store`) even when disconnected
/// stores are hidden, while keeping hidden stores in their relative order below.
pub(crate) fn reordered_after_move(
    full: &[Runner],
    visible: &[Runner],
    ix: usize,
    delta: isize,
) -> Option<Vec<Runner>> {
    let target = ix.checked_add_signed(delta)?;
    if ix >= visible.len() || target >= visible.len() {
        return None;
    }
    let mut moved = visible.to_vec();
    moved.swap(ix, target);

    let mut next = Vec::with_capacity(full.len());
    for runner in moved {
        if !next.contains(&runner) {
            next.push(runner);
        }
    }
    for &runner in full {
        if !next.contains(&runner) {
            next.push(runner);
        }
    }
    Some(next)
}

/// Compact reorderable store priority panel for Settings -> General -> Library.
pub(crate) struct StorePriorityPanel {
    /// Available eligible stores in current effective priority order.
    available: Vec<Runner>,
    /// Subset of `available` that are connected or enabled.
    active: HashSet<Runner>,
    /// Progressive disclosure: show disconnected/disabled stores as well.
    show_all: bool,
    _subscriptions: Vec<Subscription>,
}

impl StorePriorityPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let (settings, accounts, library) = {
            let m = models(cx);
            (m.settings.clone(), m.accounts.clone(), m.library.clone())
        };
        let subscriptions = vec![
            cx.observe(&settings, |this, _, cx| this.refresh(cx)),
            cx.observe(&accounts, |this, _, cx| this.refresh(cx)),
            cx.observe(&library, |this, _, cx| this.refresh(cx)),
        ];
        let mut this = Self {
            available: Vec::new(),
            active: HashSet::new(),
            show_all: false,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let has_registered = b.stores().next().is_some();
        let app = models(cx).settings.read(cx).app.clone();
        let runners_with_games: HashSet<Runner> = models(cx)
            .library
            .read(cx)
            .snapshot
            .all_games()
            .map(|g| g.runner())
            .collect();
        let accounts = models(cx).accounts.read(cx);

        let effective = app.ui.effective_store_priority();
        self.available = effective
            .into_iter()
            .filter(|&r| {
                supports_store_priority(r)
                    && if has_registered {
                        b.store(r).is_some()
                    } else {
                        r != Runner::Xbox || cfg!(target_os = "linux")
                    }
            })
            .collect();
        self.active = self
            .available
            .iter()
            .copied()
            .filter(|&r| is_store_active(r, &app, accounts, &runners_with_games))
            .collect();
        cx.notify();
    }

    fn visible_stores(&self) -> Vec<Runner> {
        if self.show_all {
            self.available.clone()
        } else {
            self.available
                .iter()
                .copied()
                .filter(|r| self.active.contains(r))
                .collect()
        }
    }

    fn move_store(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        let visible = self.visible_stores();
        let full = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .effective_store_priority();
        let Some(next) = reordered_after_move(&full, &visible, ix, delta) else {
            return;
        };
        backend(cx)
            .settings
            .update_app(|s| s.ui.set_store_priority(next));
    }

    fn render_row(
        &self,
        ix: usize,
        total: usize,
        runner: Runner,
        is_primary: bool,
        is_active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hairline = hairline_color(cx);
        let accent = legible(
            theme.primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let id = runner.id();
        let name = runner.store_name();
        let up_id = format!("store-priority-up-{id}");
        let down_id = format!("store-priority-down-{id}");

        h_flex()
            .id(ElementId::Name(format!("store-priority-row-{id}").into()))
            .debug_selector(move || format!("store-priority-row-{id}"))
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2p5()
            .px_3()
            .py_1p5()
            .when(ix > 0, |row| row.border_t_1().border_color(hairline))
            .child(
                div()
                    .w_5()
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_right()
                    .text_color(muted)
                    .child(format!("{}", ix + 1)),
            )
            .child(
                store_icon(runner)
                    .small()
                    .flex_shrink_0()
                    .text_color(if is_active { fg } else { muted }),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .when(is_active, |d| d.font_medium())
                            .text_color(if is_active { fg } else { muted })
                            .child(name),
                    )
                    .when(is_primary, |row| {
                        row.child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_medium()
                                .text_color(accent)
                                .child(Icon::new(IconName::Star).xsmall().text_color(accent))
                                .child(t("settings.store_priority.primary")),
                        )
                    })
                    .when(self.show_all && !is_active, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(muted)
                                .child(t("settings.store_priority.not_connected")),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(ElementId::Name(up_id.clone().into()))
                            .debug_selector(move || up_id.clone())
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowUp)
                            .disabled(ix == 0)
                            .tooltip(t("settings.store_priority.move_up"))
                            .accessibility_label(t_args(
                                "settings.store_priority.move_up_named",
                                &[("store", name)],
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_store(ix, -1, cx);
                            })),
                    )
                    .child(
                        Button::new(ElementId::Name(down_id.clone().into()))
                            .debug_selector(move || down_id.clone())
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowDown)
                            .disabled(ix + 1 >= total)
                            .tooltip(t("settings.store_priority.move_down"))
                            .accessibility_label(t_args(
                                "settings.store_priority.move_down_named",
                                &[("store", name)],
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_store(ix, 1, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for StorePriorityPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (has_custom, primary) = {
            let ui = &models(cx).settings.read(cx).app.ui;
            (ui.has_custom_store_priority(), ui.effective_primary_store())
        };
        let visible = self.visible_stores();
        let total = visible.len();
        let hidden_count = self.available.len().saturating_sub(self.active.len());

        let (muted, list_bg, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.background.opacity(0.45),
                theme.radius,
            )
        };
        let hairline = hairline_color(cx);

        let rows: Vec<AnyElement> = visible
            .iter()
            .enumerate()
            .map(|(ix, &runner)| {
                let is_primary = primary == Some(runner);
                let is_active = self.active.contains(&runner);
                self.render_row(ix, total, runner, is_primary, is_active, cx)
            })
            .collect();

        let toggle_all = (hidden_count > 0 || self.show_all).then(|| {
            let (label, icon) = if self.show_all {
                (
                    t("settings.store_priority.show_connected"),
                    IconName::ChevronUp,
                )
            } else {
                (t("settings.store_priority.show_all"), IconName::ChevronDown)
            };
            Button::new("store-priority-toggle-all")
                .debug_selector(|| "store-priority-toggle-all".into())
                .ghost()
                .xsmall()
                .icon(icon)
                .label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_all = !this.show_all;
                    cx.notify();
                }))
        });

        let reset = Button::new("store-priority-reset")
            .debug_selector(|| "store-priority-reset".into())
            .ghost()
            .xsmall()
            .icon(IconName::RotateCcw)
            .label(t("settings.store_priority.reset"))
            .tooltip(t("settings.store_priority.reset_tip"))
            .disabled(!has_custom)
            .on_click(|_, _, cx| {
                backend(cx)
                    .settings
                    .update_app(|s| s.ui.reset_store_priority());
            });

        v_flex()
            .id("panel-store-priority")
            .debug_selector(|| "panel-store-priority".into())
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .rounded(radius)
                    .border_1()
                    .border_color(hairline)
                    .bg(list_bg)
                    .when(rows.is_empty(), |box_el| {
                        box_el.child(
                            div()
                                .px_3()
                                .py_2p5()
                                .text_xs()
                                .text_color(muted)
                                .child(t("settings.store_priority.none_connected")),
                        )
                    })
                    .children(rows),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(h_flex().min_w_0().children(toggle_all))
                    .child(reset),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_store_priority_excludes_sideload_and_emulation() {
        assert!(!supports_store_priority(Runner::Sideload));
        assert!(!supports_store_priority(Runner::Emulation));
        for r in [
            Runner::Legendary,
            Runner::Gog,
            Runner::Nile,
            Runner::Zoom,
            Runner::Itch,
            Runner::Xbox,
            Runner::Steam,
            Runner::Launchers,
            Runner::Recomp,
        ] {
            assert!(supports_store_priority(r), "{r:?} should be eligible");
        }
    }

    #[test]
    fn reordered_after_move_promotes_connected_store_and_preserves_hidden_order() {
        let full = Runner::ALL.to_vec();
        let visible = vec![Runner::Gog, Runner::Steam];

        // Moving Steam above GOG promotes Steam to index 0 ahead of hidden stores.
        let moved_up = reordered_after_move(&full, &visible, 1, -1).expect("valid move");
        assert_eq!(moved_up.len(), Runner::ALL.len());
        assert_eq!(moved_up[0], Runner::Steam);
        assert_eq!(moved_up[1], Runner::Gog);
        assert_eq!(moved_up[2], Runner::Legendary);
        assert_eq!(moved_up[3], Runner::Nile);

        // Moving Steam back down puts GOG first again.
        let moved_down =
            reordered_after_move(&moved_up, &[Runner::Steam, Runner::Gog], 0, 1).expect("valid");
        assert_eq!(moved_down[0], Runner::Gog);
        assert_eq!(moved_down[1], Runner::Steam);
        assert_eq!(moved_down[2], Runner::Legendary);

        // Out-of-bounds moves are ignored safely.
        assert!(reordered_after_move(&full, &visible, 0, -1).is_none());
        assert!(reordered_after_move(&full, &visible, 1, 1).is_none());
    }
}
