//! Top header and adaptive single-level [`CapsuleTabs`] navigation for
//! [`WineManagerView`]: 3 tabs (`Builds`, `Prefixes`, `Options`) on wide
//! screens with split Local + Catalog panes, expanding `Builds` into
//! `Installed` and `Download` inside the same bar on narrow / Steam Deck
//! viewports so stacked pill bars never appear.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::ui::{PillTone, circle_halo};
use super::{NarrowPane, SPLIT_MIN_WIDTH_REM, WineManagerView, WineTab};
use crate::common::plain_tooltip;

impl WineManagerView {
    pub(super) fn is_narrow_builds(&self, window: &Window) -> bool {
        if self.selected_source.is_none() {
            return false;
        }
        let measured = self.viewport_size.get().width;
        let width = if measured > px(0.) {
            measured
        } else {
            irori_ui::style::visible_size(window).width
        };
        width > px(0.) && (width / window.rem_size()) < SPLIT_MIN_WIDTH_REM
    }

    pub(super) fn step_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_narrow_builds(window) {
            let slots = [
                (WineTab::Builds, NarrowPane::Installed),
                (WineTab::Builds, NarrowPane::Download),
                (WineTab::Prefixes, self.narrow_pane),
                (WineTab::Settings, self.narrow_pane),
            ];
            let current = match self.active_tab {
                WineTab::Builds => usize::from(self.narrow_pane == NarrowPane::Download),
                WineTab::Prefixes => 2,
                WineTab::Settings => 3,
            };
            let len = slots.len();
            let next_ix = if delta >= 0 {
                (current + 1) % len
            } else {
                (current + len - 1) % len
            };
            if let Some(&(next_tab, next_pane)) = slots.get(next_ix) {
                self.narrow_pane = next_pane;
                if self.active_tab == next_tab {
                    cx.notify();
                } else {
                    self.select_tab(next_tab, window, cx);
                }
            }
            return;
        }
        let next = self.active_tab.stepped(delta);
        self.select_tab(next, window, cx);
    }

    pub(super) fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let warning = cx.theme().warning;
        let hairline = hairline_color(cx);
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
                    .bg(warning)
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
        let settings_tab = CapsuleTab::new(t("manage.wine.tab.settings"))
            .icon(IconName::SlidersHorizontal)
            .debug_selector("wine-tab-settings");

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
                        .opt_badge(
                            (total_installed > 0).then(|| total_installed.to_string().into()),
                        ),
                )
                .child(
                    CapsuleTab::new(t("manage.wine.pane.download"))
                        .icon(IconName::Download)
                        .debug_selector("wine-pane-download"),
                )
                .child(prefixes_tab)
                .child(settings_tab)
                .on_click(cx.listener(|this, ix: &usize, w, cx| match *ix {
                    0 => {
                        this.narrow_pane = NarrowPane::Installed;
                        if this.active_tab == WineTab::Builds {
                            cx.notify();
                        } else {
                            this.select_tab(WineTab::Builds, w, cx);
                        }
                    }
                    1 => {
                        this.narrow_pane = NarrowPane::Download;
                        if this.active_tab == WineTab::Builds {
                            cx.notify();
                        } else {
                            this.select_tab(WineTab::Builds, w, cx);
                        }
                    }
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
                        .opt_badge(
                            (total_installed > 0).then(|| total_installed.to_string().into()),
                        ),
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

        div()
            .id("wine-header")
            .debug_selector(|| "wine-header".into())
            .flex_shrink_0()
            .w_full()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(hairline)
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
                                Some(PillTone::Accent),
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
                            .child(
                                Button::new("refresh-wine")
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::RefreshCw)
                                    .tooltip(t("manage.wine.refresh"))
                                    .accessibility_label(t("manage.wine.refresh"))
                                    .loading(self.refreshing_kind.is_some())
                                    .disabled(self.refreshing_kind.is_some())
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.refresh(window, cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
