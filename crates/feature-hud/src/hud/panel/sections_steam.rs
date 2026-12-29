//! Steam launch options helper bar and guide triggers for HudPanel.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_services::steam_launch_compose::SteamLaunchScope;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, Pill, PillTone, SectionCard, SettingRow, StoreLogo, pill_div,
};
use irori_ui::i18n::t;
use irori_ui::settings_widgets::muted;
use irori_ui::store_ports::steam_port;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;
use irori_ui_dialogs::perf::open_steam_launch_guide_dialog;
use irori_ui_dialogs::perf::steam_launch_bar::{
    compose_for_ui, feature_badge_label, flush_sidecars, save_to_steam,
};

use super::{HudPanel, HudPanelScope};

impl HudPanel {
    pub(super) fn render_scope_notice(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, text) = self.scope_notice()?;
        Some(
            div()
                .w_full()
                .pb_1()
                .child(Alert::info(id, text))
                .into_any_element(),
        )
    }

    pub(super) fn render_steam_launch_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Per-game Steam Launch Options live in the unified sidebar sync card
        // and `Launch -> Steam Launch Options` panel; keep this bar only on the
        // Global `Settings -> FPS overlay` page (Linux/macOS only; RTSS hooks
        // Steam games automatically without Steam Launch Options).
        if self.backend == irori_settings_schema::HudBackend::Rtss
            || !matches!(self.scope, HudPanelScope::Global)
        {
            return None;
        }
        let snippet = self.display.steam_snippet.clone()?;
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();

        let steam_scope = SteamLaunchScope::Global;
        let comp = compose_for_ui(&steam_scope, &self.extra_steam_args, cx);
        let feature_badges: Vec<_> = comp
            .features
            .iter()
            .map(|f| Pill::tonal(feature_badge_label(f), PillTone::Primary))
            .collect();

        let global_note = t("settings.steam_bar.scope_global_note");
        let global_tag = pill_div(
            t("settings.steam_bar.scope_global"),
            PillTone::Neutral,
            None,
            false,
            cx,
        )
        .id("hud-steam-global-scope")
        .tooltip(move |w, cx| irori_ui::tooltip::plain(global_note.clone(), w, cx));

        let (snippet_copy, comp_copy) = (snippet.clone(), comp.clone());
        let copy_btn = CapsuleBtn {
            size: Size::XSmall,
            icon: Some(IconName::Copy),
            on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.sync_live_mangohud_config(cx);
                flush_sidecars(&comp_copy, &SteamLaunchScope::Global, cx);
                cx.write_to_clipboard(ClipboardItem::new_string(snippet_copy.to_string()));
                w.push_notification(Notification::success(t("settings.hud.steam.copied")), cx);
            }))),
            ..CapsuleBtn::outline("hud-steam-copy", t("settings.common.copy"))
        };

        let save_steam_btn = match &self.scope {
            HudPanelScope::PerGame {
                id, is_steam: true, ..
            } if steam_port(cx).is_some() => {
                let (gid, line, comp_save, scope_save) =
                    (id.clone(), snippet.to_string(), comp.clone(), steam_scope);
                Some(CapsuleBtn {
                    size: Size::XSmall,
                    icon: Some(IconName::Check),
                    on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                        this.sync_live_mangohud_config(cx);
                        flush_sidecars(&comp_save, &scope_save, cx);
                        save_to_steam(gid.clone(), line.clone(), w, cx);
                    }))),
                    ..CapsuleBtn::outline("hud-steam-save", t("settings.steam_launch.save"))
                })
            }
            _ => None,
        };

        let (snippet_guide, comp_guide) = (snippet.clone(), comp);
        let how_to = t("settings.hud.steam.how_to_paste");
        let guide_btn = CapsuleBtn {
            size: Size::XSmall,
            icon: Some(IconName::CircleQuestionMark),
            tooltip: Some(how_to.clone()),
            a11y_label: Some(how_to),
            on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.sync_live_mangohud_config(cx);
                flush_sidecars(&comp_guide, &SteamLaunchScope::Global, cx);
                let weak = cx.entity().downgrade();
                let on_copy = std::rc::Rc::new(move |cx: &mut gpui_kit::App| {
                    drop(weak.update(cx, |this, cx| this.sync_live_mangohud_config(cx)));
                });
                open_steam_launch_guide_dialog(
                    Some(on_copy),
                    snippet_guide.clone(),
                    None,
                    t("settings.hud.steam.copy"),
                    t("settings.hud.steam.copied"),
                    w,
                    cx,
                );
            }))),
            ..CapsuleBtn::new("hud-steam-how-to".into(), CapsuleBtnVariant::Ghost)
        };

        let full = snippet.clone();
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
            .tooltip(move |w, cx| Tooltip::new(full.clone()).build(w, cx))
            .child(snippet);

        let left = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(StoreLogo::Steam.icon().small().text_color(c.muted))
            .child(global_tag)
            .children(feature_badges);
        let right = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(copy_btn)
            .children(save_steam_btn)
            .child(guide_btn);
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(left)
            .child(right);
        let body = v_flex()
            .w_full()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_2()
            .child(header)
            .child(code_box)
            .into_any_element();

        Some(
            SectionCard::new()
                .divided(false)
                .row(body)
                .into_any_element(),
        )
    }

    pub(super) fn render_steam_empty_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend == irori_settings_schema::HudBackend::Rtss
            || !self.is_steam()
            || self.display.steam_snippet.is_some()
        {
            return None;
        }
        Some(
            div()
                .w_full()
                .pb_1()
                .child(
                    SectionCard::new().row(
                        SettingRow::new(
                            t("settings.hud.steam.snippet_label"),
                            muted(t("settings.hud.steam.none_needed"), cx).into_any_element(),
                        )
                        .stacked(true)
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
        )
    }
}
