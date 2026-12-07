//! Steam launch options helper bar and guide triggers for HudPanel.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_ui::backend;
use irori_ui::components::StoreLogo;

use crate::hud::steam_guide::open_steam_launch_guide_dialog;
use crate::widgets::{RowState, field_row, group_panel, muted};

use super::{HudPanel, HudPanelScope};

impl HudPanel {
    pub(super) fn copy_steam_button(
        &self,
        id: &'static str,
        snippet: SharedString,
        cx: &mut Context<Self>,
    ) -> Button {
        let copied_msg = self.labels.steam_copied.clone();
        Button::new(id)
            .outline()
            .small()
            .icon(IconName::Copy)
            .label(self.labels.steam_copy.clone())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.sync_live_mangohud_config(cx);
                let scope = match &this.scope {
                    HudPanelScope::PerGame { id, .. } => {
                        irori_services::steam_launch_compose::SteamLaunchScope::PerGame(id.clone())
                    }
                    HudPanelScope::Global => {
                        irori_services::steam_launch_compose::SteamLaunchScope::Global
                    }
                };
                let comp =
                    crate::steam_launch_bar::compose_for_ui(&scope, &this.extra_steam_args, cx);
                crate::steam_launch_bar::flush_sidecars(&comp, &scope, cx);
                cx.write_to_clipboard(ClipboardItem::new_string(snippet.to_string()));
                window.push_notification(Notification::success(copied_msg.clone()), cx);
            }))
    }

    pub(super) fn how_to_paste_button(
        &self,
        id: &'static str,
        snippet: SharedString,
        cx: &mut Context<Self>,
    ) -> Button {
        let copy_label = self.labels.steam_copy.clone();
        let copied_msg = self.labels.steam_copied.clone();
        Button::new(id)
            .ghost()
            .small()
            .icon(IconName::CircleQuestionMark)
            .label(self.labels.steam_how_to_paste.clone())
            .on_click(cx.listener(move |this, _, window, cx| {
                let game_title = match &this.scope {
                    HudPanelScope::PerGame { id, .. } => backend(cx)
                        .game(id)
                        .map(|g| SharedString::from(g.title.clone())),
                    HudPanelScope::Global => None,
                };
                open_steam_launch_guide_dialog(
                    Some(cx.entity().downgrade()),
                    snippet.clone(),
                    game_title,
                    copy_label.clone(),
                    copied_msg.clone(),
                    window,
                    cx,
                );
            }))
    }

    pub(super) fn render_scope_notice(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, text) = self.scope_notice()?;
        Some(
            div()
                .w_full()
                .pb_1()
                .child(Alert::info(id, text.clone()))
                .into_any_element(),
        )
    }

    pub(super) fn render_steam_launch_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let show_steam_bar = matches!(self.scope, HudPanelScope::Global) || self.is_steam();
        let snippet = show_steam_bar
            .then(|| self.display.steam_snippet.clone())
            .flatten()?;
        let (radius, muted_bg, border_color, muted_fg, mono_font) = {
            let theme = cx.theme();
            (
                theme.radius,
                theme.muted,
                theme.border,
                theme.muted_foreground,
                theme.mono_font_family.clone(),
            )
        };
        let expanded = self.steam_expanded;
        let toggle_label = if expanded {
            self.labels.steam_hide_command.clone()
        } else {
            self.labels.steam_show_command.clone()
        };
        let toggle_icon = if expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };

        let steam_scope = match &self.scope {
            HudPanelScope::PerGame { id, .. } => {
                irori_services::steam_launch_compose::SteamLaunchScope::PerGame(id.clone())
            }
            HudPanelScope::Global => irori_services::steam_launch_compose::SteamLaunchScope::Global,
        };
        let comp =
            crate::steam_launch_bar::compose_for_ui(&steam_scope, &self.extra_steam_args, cx);
        let feature_badges: Vec<_> = comp
            .features
            .iter()
            .map(|f| {
                gpui_kit::component::tag::Tag::primary()
                    .xsmall()
                    .outline()
                    .child(crate::steam_launch_bar::feature_badge_label(f))
            })
            .collect();
        let save_steam_btn = match &self.scope {
            HudPanelScope::PerGame {
                id, is_steam: true, ..
            } if crate::stores::steam(cx).is_some() => {
                let gid = id.clone();
                let line = snippet.to_string();
                let comp_save = comp.clone();
                let scope_save = steam_scope.clone();
                Some(
                    Button::new("hud-steam-save")
                        .outline()
                        .small()
                        .rounded(crate::widgets::CAPSULE_RADIUS)
                        .icon(IconName::Check)
                        .label(irori_ui::i18n::t("settings.steam_launch.save"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.sync_live_mangohud_config(cx);
                            crate::steam_launch_bar::flush_sidecars(&comp_save, &scope_save, cx);
                            crate::steam_launch_bar::save_to_steam(
                                gid.clone(),
                                line.clone(),
                                window,
                                cx,
                            );
                        })),
                )
            }
            _ => None,
        };
        let is_global = matches!(self.scope, HudPanelScope::Global);
        let global_tag = is_global.then(|| {
            gpui_kit::component::tag::Tag::secondary()
                .xsmall()
                .outline()
                .child(irori_ui::i18n::t("settings.steam_bar.scope_global"))
        });
        let subtitle = if is_global {
            irori_ui::i18n::t("settings.steam_bar.scope_global_note")
        } else {
            self.labels.steam_card_subtitle.clone()
        };
        let header = v_flex()
            .w_full()
            .gap_2()
            .px_4()
            .py_2p5()
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_start()
                            .gap_2p5()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .pt_0p5()
                                    .flex_shrink_0()
                                    .child(StoreLogo::Steam.icon().small().text_color(muted_fg)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(self.labels.steam_snippet_label.clone()),
                                            )
                                            .children(global_tag)
                                            .children(feature_badges),
                                    )
                                    .child(div().text_xs().text_color(muted_fg).child(subtitle)),
                            ),
                    )
                    .child(
                        Button::new("hud-steam-toggle")
                            .ghost()
                            .small()
                            .flex_shrink_0()
                            .icon(toggle_icon)
                            .accessibility_label(toggle_label.clone())
                            .tooltip(toggle_label)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.steam_expanded = !this.steam_expanded;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(self.copy_steam_button("hud-steam-copy", snippet.clone(), cx))
                    .children(save_steam_btn)
                    .child(self.how_to_paste_button("hud-steam-how-to", snippet.clone(), cx)),
            );

        let code_box = div()
            .id("hud-steam-snippet")
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .rounded(radius)
            .bg(muted_bg)
            .border_1()
            .border_color(border_color)
            .overflow_hidden()
            .text_xs()
            .font_family(mono_font)
            .tooltip({
                let full = snippet.clone();
                move |window, cx| Tooltip::new(full.clone()).build(window, cx)
            })
            .child(snippet);

        Some(
            group_panel(cx)
                .child(header)
                .when(expanded, |panel| {
                    panel.child(
                        div()
                            .w_full()
                            .border_t_1()
                            .border_color(border_color)
                            .px_4()
                            .py_2p5()
                            .child(code_box),
                    )
                })
                .into_any_element(),
        )
    }

    pub(super) fn render_steam_empty_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.is_steam() || self.display.steam_snippet.is_some() {
            return None;
        }
        let row = field_row(
            RowState {
                label: self.labels.steam_snippet_label.clone(),
                stacked: true,
                ..Default::default()
            },
            muted(self.labels.steam_none_needed.clone(), cx).into_any_element(),
            cx,
        );
        Some(
            div()
                .w_full()
                .pb_1()
                .child(group_panel(cx).child(row))
                .into_any_element(),
        )
    }
}
