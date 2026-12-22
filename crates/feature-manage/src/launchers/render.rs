//! Focused detail and top-level Render for LaunchersSection.

use std::path::PathBuf;

use gpui_kit::component::switch::Switch;
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::prefix::{default_prefix_for, is_prefix_edited, prefix_override, shorten_home_path};
use super::*;

impl LaunchersSection {
    fn render_wine_label(&self, medium: bool, cx: &App) -> AnyElement {
        h_flex()
            .id("launchers-wine-label")
            .items_center()
            .gap_1p5()
            .child(muted_sm(t("manage.launchers.wine"), cx).when(medium, |el| el.font_medium()))
            .child(info_tip(
                "launchers-wine-tip",
                t("manage.launchers.wine_tooltip"),
                cx,
            ))
            .into_any_element()
    }

    fn render_prefix_card(
        &self,
        kind: Launcher,
        prefix: Option<PathBuf>,
        is_running: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = UiColors::of(cx).muted;
        if let Some(dir) = prefix {
            let open_dir = dir.clone();
            let open_btn = Button::new("launcher-prefix-open")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::FolderOpen)
                .label(t("manage.accounts.folder.open"))
                .on_click(move |_, _, cx| cx.reveal_path(&open_dir));
            return card(cx)
                .id("launcher-prefix-card")
                .debug_selector(|| "launcher-prefix-card".to_string())
                .p_4()
                .gap_3()
                .child(
                    row_between()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    heading_xs(t("manage.accounts.folder.prefix_title"), cx)
                                        .truncate(),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .truncate()
                                        .child(shorten_home_path(&dir)),
                                )
                                .child(muted_xs(t("manage.accounts.folder.prefix_source"), cx)),
                        )
                        .child(open_btn),
                )
                .into_any_element();
        }

        let default = default_prefix_for(kind, cx);
        let raw = self
            .prefix_inputs
            .get(&kind)
            .map(|input| input.read(cx).value())
            .unwrap_or_default();
        let is_edited = is_prefix_edited(raw.as_ref(), &default);
        let hint = if prefix_override(raw.as_ref(), &default).is_some() {
            t_args(
                "manage.launchers.prefix.custom_hint",
                &[("launcher", kind.display_name())],
            )
        } else {
            t("manage.launchers.prefix.default_hint")
        };
        let input_row = self.prefix_inputs.get(&kind).map(|input| {
            let input_id = format!("launcher-{}-prefix-input", kind.id());
            let browse_id = format!("launcher-{}-prefix-browse", kind.id());
            let reset_id = format!("launcher-{}-prefix-reset", kind.id());
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(ElementId::Name(input_id.clone().into()))
                        .flex_1()
                        .min_w(rems(12.))
                        .debug_selector(move || input_id.clone())
                        .when(is_running, |el| el.opacity(0.6))
                        .child(capsule_input(
                            input,
                            Some(
                                Icon::new(IconName::Folder)
                                    .xsmall()
                                    .text_color(muted)
                                    .into_any_element(),
                            ),
                            true,
                            false,
                            window,
                            cx,
                        )),
                )
                .child(
                    Button::new(ElementId::Name(browse_id.clone().into()))
                        .debug_selector(move || browse_id.clone())
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::FolderOpen)
                        .label(t("manage.launchers.prefix.browse"))
                        .disabled(is_running)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.browse_prefix(kind, window, cx)
                        })),
                )
                .when(is_edited, |row| {
                    row.child(
                        Button::new(ElementId::Name(reset_id.clone().into()))
                            .debug_selector(move || reset_id.clone())
                            .small()
                            .ghost()
                            .rounded_full()
                            .icon(IconName::RotateCcw)
                            .label(t("manage.launchers.prefix.reset"))
                            .disabled(is_running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.reset_prefix(kind, window, cx)
                            })),
                    )
                })
        });
        card(cx)
            .id("launcher-prefix-card")
            .debug_selector(|| "launcher-prefix-card".to_string())
            .p_4()
            .gap_2p5()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                heading_xs(t("manage.launchers.prefix.label"), cx)
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(info_tip(
                                format!("launcher-{}-prefix-hint", kind.id()),
                                hint,
                                cx,
                            )),
                    )
                    .children(input_row),
            )
            .into_any_element()
    }

    fn render_focused_detail(
        &self,
        kind: Launcher,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(status) = self.statuses.iter().find(|s| s.launcher == kind).cloned() else {
            return div().into_any_element();
        };
        let prefix = status
            .setup
            .as_ref()
            .map(|s| s.prefix.clone())
            .filter(|p| !p.as_os_str().is_empty());
        let is_running = self.running.contains_key(&kind);
        let c = UiColors::of(cx);
        let group_box = cx.theme().group_box;
        let prefix_card =
            (!cfg!(windows)).then(|| self.render_prefix_card(kind, prefix, is_running, window, cx));
        let wine_bar = (!cfg!(windows)).then(|| {
            card(cx)
                .id("launcher-wine-default-card")
                .p_4()
                .gap_3()
                .child(
                    row_between()
                        .flex_wrap()
                        .gap_3()
                        .child(self.render_wine_label(true, cx))
                        .child(crate::common::capsule_select(
                            &self.wine_select,
                            IconName::Wrench,
                            Some(rems(18.)),
                            window,
                            cx,
                        )),
                )
                .into_any_element()
        });

        let brand_logo = irori_ui::components::StoreLogo::of_launcher(kind.id());
        let accent_icon = legible(c.primary, &[group_box, c.secondary], ICON_CONTRAST, cx);
        let hero = div()
            .id(ElementId::Name(
                format!("launcher-detail-hero-{}", kind.id()).into(),
            ))
            .debug_selector(move || format!("launcher-detail-{}", kind.id()))
            .relative()
            .overflow_hidden()
            .rounded(rems(1.0))
            .border_1()
            .border_color(c.hairline)
            .bg(group_box)
            .p_5()
            .when_some(brand_logo, |el, logo| {
                el.child(
                    div()
                        .absolute()
                        .right(rems(-1.0))
                        .top(rems(-1.5))
                        .text_color(c.primary.opacity(0.06))
                        .child(logo.icon().size(rems(8.5))),
                )
            })
            .child(
                h_flex()
                    .relative()
                    .items_center()
                    .gap_4()
                    .child(
                        h_flex()
                            .size(rems(3.25))
                            .rounded_full()
                            .bg(c.primary.opacity(0.16))
                            .border_1()
                            .border_color(c.primary.opacity(0.45))
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(
                                brand_logo
                                    .map(|l| l.icon().size(rems(1.65)).text_color(accent_icon))
                                    .unwrap_or_else(|| {
                                        Icon::new(IconName::Rocket)
                                            .size(rems(1.45))
                                            .text_color(accent_icon)
                                    }),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .truncate()
                                    .child(kind.display_name()),
                            )
                            .child(muted_sm(about_launcher(kind), cx)),
                    ),
            );

        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .child(self.render_card(&status, cx))
            .children(prefix_card)
            .children(wine_bar)
            .into_any_element()
    }

    fn render_focused_xbox_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(status) = self.xbox else {
            return div().into_any_element();
        };
        let enabled = models(cx).settings.read(cx).app.third_party_launchers;
        let c = UiColors::of(cx);
        let group_box = cx.theme().group_box;
        let accent = c.success;
        let accent_icon = legible(accent, &[group_box, c.secondary], ICON_CONTRAST, cx);
        let hero = div()
            .id("launcher-detail-hero-xbox")
            .debug_selector(|| "launcher-detail-xbox".into())
            .relative()
            .overflow_hidden()
            .rounded(rems(1.0))
            .border_1()
            .border_color(c.hairline)
            .bg(group_box)
            .p_5()
            .child(
                div()
                    .absolute()
                    .right(rems(-1.0))
                    .top(rems(-1.5))
                    .text_color(accent.opacity(0.06))
                    .child(crate::accounts::store_icon(Runner::Xbox).size(rems(8.5))),
            )
            .child(
                h_flex()
                    .relative()
                    .items_center()
                    .gap_4()
                    .child(
                        h_flex()
                            .size(rems(3.25))
                            .rounded_full()
                            .bg(accent.opacity(0.16))
                            .border_1()
                            .border_color(accent.opacity(0.45))
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(
                                crate::accounts::store_icon(Runner::Xbox)
                                    .size(rems(1.65))
                                    .text_color(accent_icon),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .truncate()
                                    .child(irori_ui::store_ports::launchers::XBOX_APP),
                            )
                            .child(muted_sm(t("manage.launchers.about.xbox"), cx)),
                    ),
            );

        let visibility_card = status.supported.then(|| {
            let subtitle = if !enabled && status.games > 0 {
                match status.games {
                    1 => t("manage.launchers.xbox.detected_hidden_one"),
                    n => t_args(
                        "manage.launchers.xbox.detected_hidden_other",
                        &[("count", &n.to_string())],
                    ),
                }
            } else {
                t("manage.launchers.xbox.show_in_library_help")
            };
            card(cx)
                .id("launcher-xbox-visibility-card")
                .debug_selector(|| "launcher-xbox-visibility-card".into())
                .p_4()
                .child(
                    row_between()
                        .gap_4()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .child(t("manage.launchers.xbox.show_in_library")),
                                )
                                .child(muted_xs(subtitle, cx)),
                        )
                        .child(
                            div()
                                .debug_selector(|| "launcher-xbox-show-in-library".into())
                                .child(
                                    Switch::new("launcher-xbox-show-in-library")
                                        .checked(enabled)
                                        .on_click(|checked, _, cx| {
                                            set_third_party_launchers_enabled(*checked, cx);
                                        }),
                                ),
                        ),
                )
                .into_any_element()
        });

        v_flex()
            .w_full()
            .gap_4()
            .child(hero)
            .children(visibility_card)
            .child(self.render_xbox_card(status, cx))
            .into_any_element()
    }
}

impl Render for LaunchersSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.focused {
            Some(LauncherFocus::Launcher(kind)) => {
                return self.render_focused_detail(kind, window, cx);
            }
            Some(LauncherFocus::XboxApp) => {
                return self.render_focused_xbox_detail(cx);
            }
            None => {}
        }
        let mut cards: Vec<AnyElement> = self
            .statuses
            .clone()
            .iter()
            .map(|s| self.render_card(s, cx))
            .collect();
        if !cfg!(target_os = "linux") {
            cards.extend(self.xbox.map(|x| self.render_xbox_card(x, cx)));
        }
        let max_cols = if cfg!(target_os = "linux") { 4 } else { 5 };
        v_flex()
            .gap_4()
            .child(
                row_between()
                    .gap_6()
                    .flex_wrap()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_lg()
                                    .font_semibold()
                                    .child(t("manage.launchers.title")),
                            )
                            .child(muted_sm(
                                if cfg!(windows) {
                                    t("manage.launchers.description_windows")
                                } else {
                                    t("manage.launchers.description")
                                },
                                cx,
                            )),
                    )
                    .when(!cfg!(windows), |bar| {
                        bar.child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(self.render_wine_label(false, cx))
                                .child(crate::common::capsule_select(
                                    &self.wine_select,
                                    IconName::Wrench,
                                    Some(rems(16.)),
                                    window,
                                    cx,
                                )),
                        )
                    }),
            )
            .child(crate::common::card_grid_capped(
                &self.grid_width,
                20.,
                max_cols,
                cards,
                window,
            ))
            .into_any_element()
    }
}
