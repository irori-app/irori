//! Top header and adaptive single-level [`CapsuleTabs`] navigation for [`WineManagerView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use super::ui::circle_halo;
use super::{NarrowPane, SPLIT_MIN_WIDTH_REM, WineManagerView, WineTab};
use crate::common::plain_tooltip;

impl WineManagerView {
    pub(super) fn is_narrow_builds(&self, window: &Window) -> bool {
        if self.selected_source.is_none() {
            return false;
        }
        let width = self.viewport_dims(window).width;
        !self.split_view || width / window.rem_size() < SPLIT_MIN_WIDTH_REM
    }

    fn select_narrow_pane(
        &mut self,
        pane: NarrowPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.narrow_pane = pane;
        if self.active_tab == WineTab::Builds {
            cx.notify();
        } else {
            self.select_tab(WineTab::Builds, window, cx);
        }
    }

    pub(super) fn step_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_narrow_builds(window) {
            let slots = [
                (WineTab::Builds, NarrowPane::Installed),
                (WineTab::Builds, NarrowPane::Download),
                (WineTab::Prefixes, self.narrow_pane),
                (WineTab::Settings, self.narrow_pane),
            ];
            let cur = match self.active_tab {
                WineTab::Builds => usize::from(self.narrow_pane == NarrowPane::Download),
                WineTab::Prefixes => 2,
                WineTab::Settings => 3,
            };
            let next_ix = if delta >= 0 {
                (cur + 1) % slots.len()
            } else {
                (cur + slots.len() - 1) % slots.len()
            };
            if let Some(&(tab, pane)) = slots.get(next_ix) {
                if tab == WineTab::Builds {
                    self.select_narrow_pane(pane, window, cx);
                } else {
                    self.select_tab(tab, window, cx);
                }
            }
            return;
        }
        self.select_tab(self.active_tab.stepped(delta), window, cx);
    }

    pub(super) fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (total_installed, _) = self.build_counts();
        let prefix_counts = self.prefix_counts();
        let unused_dot = prefix_counts.and_then(|(_, unused)| {
            (unused > 0).then(|| {
                let tip = if unused == 1 {
                    t("manage.wine.prefixes.unused_one")
                } else {
                    t_args(
                        "manage.wine.prefixes.unused_other",
                        &[("count", &unused.to_string())],
                    )
                };
                div()
                    .id("wine-prefixes-unused-dot")
                    .w_1p5()
                    .h_1p5()
                    .rounded_full()
                    .bg(c.warning)
                    .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                    .into_any_element()
            })
        });

        let prefixes_tab = CapsuleTab::new(t("manage.wine.tab.prefixes"))
            .icon(IconName::Folder)
            .debug_selector("wine-tab-prefixes")
            .opt_badge(
                prefix_counts
                    .filter(|(total, _)| *total > 0)
                    .map(|(total, _)| total.to_string().into()),
            )
            .opt_suffix(unused_dot);
        let settings_changed_dot = {
            let app = &models(cx).settings.read(cx).app;
            (app.ui.highlight_changed_settings && super::settings_tab::wine_settings_changed(app))
                .then(|| {
                    div()
                        .debug_selector(|| "wine-tab-changed-dot-settings".into())
                        .flex_none()
                        .w_1p5()
                        .h_1p5()
                        .rounded_full()
                        .bg(c.warning)
                        .into_any_element()
                })
        };
        let settings_tab = CapsuleTab::new(t("manage.wine.tab.settings"))
            .icon(IconName::SlidersHorizontal)
            .debug_selector("wine-tab-settings")
            .opt_suffix(settings_changed_dot);

        let inst_badge = (total_installed > 0).then(|| total_installed.to_string().into());
        let switcher = if self.is_narrow_builds(window) {
            let selected = match self.active_tab {
                WineTab::Builds => usize::from(self.narrow_pane == NarrowPane::Download),
                WineTab::Prefixes => 2,
                WineTab::Settings => 3,
            };
            CapsuleTabs::new("wine-tabs")
                .selected_index(selected)
                .child(
                    CapsuleTab::new(t("manage.wine.pane.installed"))
                        .icon(IconName::HardDrive)
                        .debug_selector("wine-pane-installed")
                        .opt_badge(inst_badge),
                )
                .child(
                    CapsuleTab::new(t("manage.wine.pane.download"))
                        .icon(IconName::Download)
                        .debug_selector("wine-pane-download"),
                )
                .child(prefixes_tab)
                .child(settings_tab)
                .on_click(cx.listener(|this, ix: &usize, w, cx| match *ix {
                    0 => this.select_narrow_pane(NarrowPane::Installed, w, cx),
                    1 => this.select_narrow_pane(NarrowPane::Download, w, cx),
                    2 => this.select_tab(WineTab::Prefixes, w, cx),
                    _ => this.select_tab(WineTab::Settings, w, cx),
                }))
        } else {
            CapsuleTabs::new("wine-tabs")
                .selected_index(self.active_tab.index())
                .child(
                    CapsuleTab::new(t("manage.wine.tab.builds"))
                        .icon(IconName::Package)
                        .debug_selector("wine-tab-builds")
                        .opt_badge(inst_badge),
                )
                .child(prefixes_tab)
                .child(settings_tab)
                .on_click(cx.listener(|this, ix: &usize, w, cx| {
                    this.select_tab(WineTab::from_index(*ix), w, cx);
                }))
        };

        let title = if cfg!(target_os = "macos") {
            t("manage.wine.title_macos")
        } else {
            t("manage.wine.title")
        };
        let refresh_tip = t("manage.wine.refresh");
        let refreshing = self.refreshing_kind.is_some();

        div()
            .id("wine-header")
            .debug_selector(|| "wine-header".into())
            .flex_shrink_0()
            .w_full()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2p5()
                            .items_center()
                            .child(circle_halo(
                                IconName::Wine,
                                Some(PillTone::Primary),
                                rems(1.9),
                                cx,
                            ))
                            .child(div().text_2xl().font_bold().truncate().child(title)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .items_center()
                            .child(switcher)
                            .when(
                                self.active_tab == WineTab::Builds
                                    && self.selected_source.is_some()
                                    && self.viewport_dims(window).width / window.rem_size()
                                        >= SPLIT_MIN_WIDTH_REM,
                                |r| {
                                    r.child(
                                        Button::new("wine-split")
                                            .debug_selector(|| "wine-split".into())
                                            .ghost()
                                            .rounded_full()
                                            .icon(if self.split_view {
                                                IconName::PanelLeftClose
                                            } else {
                                                IconName::PanelLeftOpen
                                            })
                                            .tooltip(t("manage.wine.split"))
                                            .accessibility_label(t("manage.wine.split"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.split_view = !this.split_view;
                                                cx.notify();
                                            })),
                                    )
                                },
                            )
                            .child(
                                Button::new("refresh-wine")
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::RefreshCw)
                                    .tooltip(refresh_tip.clone())
                                    .accessibility_label(refresh_tip)
                                    .loading(refreshing)
                                    .disabled(refreshing)
                                    .on_click(cx.listener(|this, _, w, cx| this.refresh(w, cx))),
                            ),
                    ),
            )
            .into_any_element()
    }
}
