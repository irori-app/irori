//! Steam launch options helper bar and guide triggers for HudPanel.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_services::steam_launch_compose::SteamLaunchScope;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;
use irori_ui::surface::surface_inset;

use crate::hud::steam_guide::open_steam_launch_guide_dialog;
use crate::steam_launch_bar::{compose_for_ui, feature_badge_label, flush_sidecars, save_to_steam};
use crate::widgets::{
    CAPSULE_RADIUS, RowState, field_row, group_panel, muted, neutral_pill_tag, plain_tooltip,
    semantic_pill_tag,
};

use super::{HudPanel, HudPanelScope};

impl HudPanel {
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
        // Per-game Steam Launch Options live in the unified sidebar sync card
        // and `Launch -> Steam Launch Options` panel; keep this bar only on the
        // Global `Settings -> FPS overlay` page (Linux/macOS only; RTSS hooks
        // Steam games automatically without Steam Launch Options).
        if self.backend == irori_core::HudBackend::Rtss
            || !matches!(self.scope, HudPanelScope::Global)
        {
            return None;
        }
        let snippet = self.display.steam_snippet.clone()?;
        let (primary, muted_fg, mono_font) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.muted_foreground,
                theme.mono_font_family.clone(),
            )
        };

        let steam_scope = SteamLaunchScope::Global;
        let comp = compose_for_ui(&steam_scope, &self.extra_steam_args, cx);
        let feature_badges: Vec<_> = comp
            .features
            .iter()
            .map(|f| semantic_pill_tag(feature_badge_label(f), primary, cx))
            .collect();

        let global_note = t("settings.steam_bar.scope_global_note");
        let global_tag = div()
            .id("hud-steam-global-scope")
            .tooltip(move |window, cx| plain_tooltip(global_note.clone(), window, cx))
            .child(neutral_pill_tag(t("settings.steam_bar.scope_global"), cx));

        let snippet_copy = snippet.clone();
        let copied_msg = self.labels.steam_copied.clone();
        let comp_copy = comp.clone();
        let copy_btn = Button::new("hud-steam-copy")
            .outline()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Copy)
            .label(t("settings.common.copy"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.sync_live_mangohud_config(cx);
                flush_sidecars(&comp_copy, &SteamLaunchScope::Global, cx);
                cx.write_to_clipboard(ClipboardItem::new_string(snippet_copy.to_string()));
                window.push_notification(Notification::success(copied_msg.clone()), cx);
            }));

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
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Check)
                        .label(t("settings.steam_launch.save"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.sync_live_mangohud_config(cx);
                            flush_sidecars(&comp_save, &scope_save, cx);
                            save_to_steam(gid.clone(), line.clone(), window, cx);
                        })),
                )
            }
            _ => None,
        };

        let snippet_guide = snippet.clone();
        let copy_label = self.labels.steam_copy.clone();
        let copied_guide_msg = self.labels.steam_copied.clone();
        let comp_guide = comp;
        let guide_btn = Button::new("hud-steam-how-to")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::CircleQuestionMark)
            .tooltip(self.labels.steam_how_to_paste.clone())
            .accessibility_label(self.labels.steam_how_to_paste.clone())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.sync_live_mangohud_config(cx);
                flush_sidecars(&comp_guide, &SteamLaunchScope::Global, cx);
                open_steam_launch_guide_dialog(
                    Some(cx.entity().downgrade()),
                    snippet_guide.clone(),
                    None,
                    copy_label.clone(),
                    copied_guide_msg.clone(),
                    window,
                    cx,
                );
            }));

        let code_box = surface_inset(cx)
            .id("hud-steam-snippet")
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .overflow_hidden()
            .truncate()
            .text_xs()
            .font_family(mono_font)
            .tooltip({
                let full = snippet.clone();
                move |window, cx| Tooltip::new(full.clone()).build(window, cx)
            })
            .child(snippet);

        Some(
            group_panel(cx)
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .px_4()
                        .py_3()
                        .gap_2()
                        .child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .min_w_0()
                                        .child(StoreLogo::Steam.icon().small().text_color(muted_fg))
                                        .child(global_tag)
                                        .children(feature_badges),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .child(copy_btn)
                                        .children(save_steam_btn)
                                        .child(guide_btn),
                                ),
                        )
                        .child(code_box),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_steam_empty_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend == irori_core::HudBackend::Rtss
            || !self.is_steam()
            || self.display.steam_snippet.is_some()
        {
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
