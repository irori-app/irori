//! Presentation shell for `HexPatchesPanel`: adaptive width cap, compact
//! target file selector with contextual status/anti-cheat pills, and 1-col /
//! 2-col layout orchestration.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::select::Select;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services_media_tuning::hex_patch::{HexBackupState, HexGameStatus};
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone, pill_div};
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::{CAPSULE_RADIUS, capsule_input_shell, group_panel};

use super::{HexPatchesPanel, LoadState};

impl Render for HexPatchesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                this.label_input.update(cx, |i, cx| {
                    i.set_placeholder(t("settings.hex.custom.name_placeholder"), window, cx);
                });
            });
        }
        let c = UiColors::of(cx);
        match &self.load {
            LoadState::Idle | LoadState::Loading => group_panel(cx)
                .max_w(rems(52.))
                .p_6()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Icon::new(IconName::LoaderCircle)
                                .small()
                                .text_color(c.muted),
                        )
                        .child(div().text_sm().child(t("settings.hex.loading"))),
                )
                .into_any_element(),
            LoadState::Failed(err) => group_panel(cx)
                .max_w(rems(52.))
                .p_5()
                .child(
                    v_flex()
                        .gap_3()
                        .child(div().text_sm().text_color(c.danger).child(err.clone()))
                        .child(
                            Button::new("hex-retry")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.retry"))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.reload(window, cx)),
                                ),
                        ),
                )
                .into_any_element(),
            LoadState::Ready(status) => {
                let status = (**status).clone();
                self.render_ready(&status, window, cx)
            }
        }
    }
}

impl HexPatchesPanel {
    fn render_ready(
        &self,
        status: &HexGameStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let has_backups = !status.entries.is_empty();
        let max_w = if has_backups { rems(72.) } else { rems(52.) };

        let top_bar = self.render_target_bar(status, cx);
        let custom_card = self.render_custom_card(has_backups, cx);

        let body = if has_backups {
            let backup_card = self.render_backups_card(status, cx);
            if viewport_rem >= 72.0 {
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(v_flex().flex_1().min_w_0().gap_4().child(custom_card))
                    .child(
                        v_flex()
                            .w(rems(28.))
                            .flex_shrink_0()
                            .min_w_0()
                            .gap_4()
                            .child(backup_card),
                    )
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .gap_4()
                    .child(custom_card)
                    .child(backup_card)
                    .into_any_element()
            }
        } else {
            custom_card
        };

        v_flex()
            .id("hex-patches-panel")
            .w_full()
            .max_w(max_w)
            .gap_4()
            .child(top_bar)
            .child(body)
            .into_any_element()
    }

    fn render_target_bar(&self, status: &HexGameStatus, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono_font = cx.theme().mono_font_family.clone();

        let status_tag = match self.selected_entry(status).map(|e| e.state) {
            Some(HexBackupState::BackedUp) => Some(Pill::tonal(
                t("settings.hex.status.backed_up"),
                PillTone::Success,
            )),
            Some(HexBackupState::ModifiedExternally) => Some(Pill::tonal(
                t("settings.hex.status.updated"),
                PillTone::Warning,
            )),
            _ => None,
        };

        let anticheat_pill = (!status.anticheat.is_empty()).then(|| {
            let ac_names = status.anticheat.join(", ");
            let tip = t_args("settings.hex.anticheat.body", &[("anticheat", &ac_names)]);
            pill_div(
                ac_names.into(),
                PillTone::Warning,
                Some(IconName::TriangleAlert),
                false,
                cx,
            )
            .id("hex-anticheat-pill")
            .tooltip(move |window, cx| irori_ui::tooltip::plain(tip.clone(), window, cx))
        });

        group_panel(cx)
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(irori_ui::style::caption(t("settings.hex.target.label"), cx))
                            .children(status_tag)
                            .children(anticheat_pill),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().min_w(rems(14.)).child(
                                    capsule_input_shell(cx)
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(IconName::FileBraces)
                                                .xsmall()
                                                .flex_shrink_0()
                                                .text_color(c.muted),
                                        )
                                        .child(
                                            div().flex_1().min_w_0().font_family(mono_font).child(
                                                Select::new(&self.binary_select)
                                                    .appearance(false)
                                                    .small()
                                                    .placeholder(t("settings.hex.target.empty")),
                                            ),
                                        ),
                                ),
                            )
                            .child(
                                Button::new("hex-choose-file")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::FolderOpen)
                                    .label(t("settings.hex.target.choose"))
                                    .disabled(self.busy.is_some())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.choose_custom_file(window, cx)
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}
