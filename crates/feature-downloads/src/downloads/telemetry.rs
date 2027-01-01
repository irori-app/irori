//! 2-column Bento telemetry strip for [`DownloadsView`]: Transfer rate vertical
//! bar chart on the left (~60%) and Storage panel on the right (~40%), stacking
//! vertically in narrow windows and expanding to 100% when only one card is active.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, px, relative, rems,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _};
use irori_ui::i18n::t;
use irori_ui::models;

use super::speed::SpeedHistory;
use super::{DownloadsView, space};
use crate::common::card;
use crate::format;

/// Number of vertical bars displayed in the Transfer rate chart.
const TELEMETRY_BARS: usize = 32;
/// Content-area width threshold (in rems) below which the 2-column Bento stacks vertically.
const NARROW_BENTO_REM: f32 = 52.0;

const KIB: f64 = 1024.0;
const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Split a transfer rate in bytes/sec into `(numeric_value, unit_label)` for
/// prominent tabular display.
pub(crate) fn rate_parts(bytes_per_sec: u64) -> (String, &'static str) {
    let v = bytes_per_sec as f64;
    if v >= GIB {
        (format!("{:.1}", v / GIB), "GiB/s")
    } else if v >= MIB {
        (format!("{:.1}", v / MIB), "MiB/s")
    } else if v >= KIB {
        (format!("{:.0}", v / KIB), "KiB/s")
    } else {
        (format!("{bytes_per_sec}"), "B/s")
    }
}

/// Pick a clean even ceiling for the bar chart y-axis along with exact top/mid
/// reference guide labels and the matching unit string.
pub(crate) fn chart_scale(peak_bytes: u64) -> (u64, String, String, &'static str) {
    if peak_bytes == 0 {
        return (1, String::new(), String::new(), "B/s");
    }
    let v = peak_bytes as f64;
    let (unit, unit_label) = if v >= GIB {
        (GIB, "GiB/s")
    } else if v >= MIB {
        (MIB, "MiB/s")
    } else if v >= KIB {
        (KIB, "KiB/s")
    } else {
        (1.0, "B/s")
    };
    let peak_units = v / unit;
    // Always pick an even step so `ceil_units / 2` is an exact integer and
    // top/mid guide lines can never collide or round asymmetrically.
    let step = if peak_units <= 10.0 {
        2.0
    } else if peak_units <= 40.0 {
        10.0
    } else if peak_units <= 200.0 {
        20.0
    } else if peak_units <= 500.0 {
        50.0
    } else {
        100.0
    };
    let ceil_units = (peak_units / step).ceil().max(1.0) * step;
    let ceil_bytes = (ceil_units * unit).round() as u64;
    let max_label = format!("{:.0}", ceil_units);
    let mid_label = format!("{:.0}", ceil_units / 2.0);
    (ceil_bytes.max(peak_bytes), max_label, mid_label, unit_label)
}

/// Return the trailing `TELEMETRY_BARS` download samples from `history`.
pub(crate) fn recent_bar_samples(history: &SpeedHistory) -> Vec<u64> {
    let total = history.len();
    let skip = total.saturating_sub(TELEMETRY_BARS);
    history.samples().skip(skip).map(|s| s.download).collect()
}

/// Progressive bar opacity brightening from the oldest visible bar (`0.22`)
/// to the newest bar (`1.0`).
pub(crate) fn bar_opacity(index: usize, count: usize) -> f32 {
    if count <= 1 {
        1.0
    } else {
        0.22 + (index as f32 / (count - 1) as f32) * 0.78
    }
}

impl DownloadsView {
    /// Unified 2-column Bento telemetry strip (Transfer rate + Storage),
    /// stacking on narrow windows and expanding to 100% if only one panel applies.
    pub(super) fn render_telemetry(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let web = &models(cx).downloads.read(cx).web;
        if !self.queue.has_active() && web.active.is_empty() {
            return None;
        }
        let store = self
            .queue
            .current
            .as_ref()
            .filter(|c| !c.paused)
            .and_then(|c| models(cx).statuses.read(cx).get(&c.item.id))
            .and_then(|s| s.progress)
            .and_then(|p| p.download_speed)
            .unwrap_or_default();
        let rate = store.saturating_add(if web.paused { 0 } else { web.total_speed });
        let samples = recent_bar_samples(&self.speeds);
        let peak = samples.iter().copied().max().unwrap_or(0);
        let expanded = self.telemetry_open;
        let color = cx.theme().primary;
        let strip = h_flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .w_full()
            .when(rate > 0, |d| {
                d.child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(format::rate(Some(rate))),
                )
            })
            .when(peak > 0, |d| {
                d.child(
                    h_flex()
                        .items_end()
                        .gap_0p5()
                        .children(samples.iter().map(|v| {
                            div()
                                .rounded_full()
                                .w(rems(0.16))
                                .h(rems(0.12 + *v as f32 / peak as f32))
                                .bg(color)
                        })),
                )
            })
            .child(div().flex_1())
            .when_some(
                self.disks
                    .iter()
                    .find(|d| d.is_short())
                    .or_else(|| self.disks.first()),
                |d, disk| {
                    d.child(
                        div()
                            .text_xs()
                            .when(disk.is_short(), |v| v.text_color(cx.theme().warning))
                            .child(space::line(disk)),
                    )
                },
            )
            .child(crate::common::cap_btn(
                "telemetry-open",
                irori_ui::components::CapsuleBtnVariant::Outline,
                Some(if expanded {
                    gpui_kit::assets::IconName::ChevronUp
                } else {
                    gpui_kit::assets::IconName::ChevronDown
                }),
                t("manage.downloads.web.transfer_rate"),
                cx.listener(|this, _, _, cx| {
                    this.telemetry_open = !this.telemetry_open;
                    cx.notify();
                }),
            ));
        Some(
            v_flex()
                .gap_2()
                .child(strip)
                .when(expanded, |d| d.children(self.telemetry_panels(window, cx)))
                .into_any_element(),
        )
    }

    fn telemetry_panels(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let speed_card = self.render_speed_bento_card(cx);
        let has_web_active = !models(cx).downloads.read(cx).web.active.is_empty();
        let storage_card = if self.queue.has_active() || has_web_active {
            space::render_storage_card(&self.disks, cx)
        } else {
            None
        };

        match (speed_card, storage_card) {
            (None, None) => None,
            (Some(single), None) | (None, Some(single)) => Some(
                div()
                    .id("downloads-telemetry")
                    .debug_selector(|| "downloads-telemetry".into())
                    .w_full()
                    .child(single)
                    .into_any_element(),
            ),
            (Some(speed), Some(storage)) => {
                let measured = self.viewport_width.get();
                let vw = if measured > px(0.) {
                    measured
                } else {
                    irori_ui::style::visible_size(window).width
                };
                let is_narrow = vw > px(0.) && (vw / window.rem_size()) < NARROW_BENTO_REM;
                let col = |grow: f32, el: AnyElement| {
                    div()
                        .flex_grow(grow)
                        .flex_shrink(1.)
                        .flex_basis(px(0.))
                        .min_w_0()
                        .child(el)
                };
                let root = if is_narrow {
                    v_flex().child(speed).child(storage)
                } else {
                    h_flex()
                        .items_stretch()
                        .child(col(3., speed))
                        .child(col(2., storage))
                };
                Some(
                    root.id("downloads-telemetry")
                        .debug_selector(|| "downloads-telemetry".into())
                        .w_full()
                        .gap_3p5()
                        .into_any_element(),
                )
            }
        }
    }

    fn transfer_heading(cx: &Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let limit = models(cx).settings.read(cx).app.max_download_speed;
        let cap = if limit == 0 {
            t("manage.downloads.unlimited").to_string()
        } else {
            format::rate(Some(u64::from(limit) * 1024))
        };
        h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(t("manage.downloads.web.transfer_rate")),
            )
            .child(
                CapsuleBtn::outline("download-cap", cap.into())
                    .xs()
                    .btn_icon(gpui_kit::assets::IconName::Gauge)
                    .on_press(|_, _, cx| {
                        irori_ui::navigate(
                            irori_ui::Route::Settings("field:maxDownloadSpeed".into()),
                            cx,
                        )
                    }),
            )
    }

    fn render_speed_bento_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let store_id = self
            .queue
            .current
            .as_ref()
            .filter(|c| !c.paused)
            .map(|c| c.item.id.clone());
        let store_speed = store_id
            .as_ref()
            .and_then(|id| models(cx).statuses.read(cx).get(id))
            .and_then(|s| s.progress)
            .and_then(|p| p.download_speed)
            .unwrap_or(0);
        let (web_transferring, web_speed) = {
            let web = &models(cx).downloads.read(cx).web;
            let transferring =
                !web.paused && web.active.iter().any(|w| w.state.is_network_active());
            (transferring, if transferring { web.total_speed } else { 0 })
        };
        if store_id.is_none() && !web_transferring {
            return None;
        }

        let live_rate = store_speed.saturating_add(web_speed);
        let current_rate = if live_rate > 0 || self.speeds.latest_download().is_none() {
            live_rate
        } else {
            self.speeds.latest_download().unwrap_or(0)
        };
        let (rate_num, rate_unit) = rate_parts(current_rate);
        let peak_text = format::rate(self.speeds.peak_download());
        let avg_text = format::rate(self.speeds.average_download());

        let bars = recent_bar_samples(&self.speeds);
        let bar_peak = bars.iter().copied().max().unwrap_or(0);
        let (ceil, max_raw, mid_label, chart_unit) = chart_scale(bar_peak);
        let show_chart_unit = chart_unit != rate_unit && !max_raw.is_empty();
        let max_label = if show_chart_unit {
            format!("{max_raw} {chart_unit}")
        } else {
            max_raw
        };
        let has_bars = bar_peak > 0 && !bars.is_empty();

        let theme = cx.theme();
        let primary = theme.primary;
        let border = irori_ui::surface::hairline_color(cx);
        let muted = theme.muted_foreground;
        let card_bg = theme.group_box;
        let mono = theme.mono_font_family.clone();

        let chart_body: AnyElement = if has_bars {
            let count = bars.len();
            let leading_empty = TELEMETRY_BARS.saturating_sub(count);
            h_flex()
                .relative()
                .size_full()
                .items_end()
                .gap_1()
                .pr(if show_chart_unit {
                    rems(4.5)
                } else {
                    rems(2.5)
                })
                .children((0..leading_empty).map(|_| div().flex_1().h(px(0.))))
                .children(bars.into_iter().enumerate().map(|(ix, sample)| {
                    let frac = (sample as f64 / ceil as f64).clamp(0.04, 1.0) as f32;
                    let opacity = bar_opacity(ix, count);
                    div()
                        .flex_1()
                        .h(relative(frac))
                        .rounded_t(rems(0.2))
                        .bg(primary.opacity(opacity))
                }))
                .into_any_element()
        } else {
            div()
                .relative()
                .size_full()
                .flex()
                .items_center()
                .text_xs()
                .text_color(muted)
                .child(t("manage.downloads.measuring"))
                .into_any_element()
        };

        let stat_col = |label: gpui_kit::SharedString, val: String| {
            v_flex()
                .items_end()
                .gap_0p5()
                .child(div().text_xs().text_color(muted).child(label))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .font_family(mono.clone())
                        .child(val),
                )
        };
        let guide = |top_rem: f32, alpha: f32, label: String| {
            div()
                .absolute()
                .top(rems(top_rem))
                .left_0()
                .right_0()
                .border_t_1()
                .border_color(border.opacity(alpha))
                .flex()
                .justify_end()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted.opacity(0.7))
                        .bg(card_bg)
                        .pl_1()
                        .mt(rems(-0.6))
                        .child(label),
                )
        };

        Some(
            card(cx)
                .id("downloads-telemetry-speed")
                .debug_selector(|| "downloads-telemetry-speed".into())
                .h_full()
                .p_4()
                .justify_between()
                .gap_4()
                .child(
                    h_flex()
                        .items_start()
                        .justify_between()
                        .gap_4()
                        .child(
                            v_flex().gap_1().child(Self::transfer_heading(cx)).child(
                                h_flex()
                                    .items_baseline()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_3xl()
                                            .font_semibold()
                                            .font_family(mono.clone())
                                            .line_height(rems(1.9))
                                            .child(rate_num),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .text_color(primary)
                                            .child(rate_unit),
                                    ),
                            ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_5()
                                .child(stat_col(t("manage.downloads.telemetry.peak"), peak_text))
                                .child(stat_col(t("manage.downloads.telemetry.avg"), avg_text)),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(rems(7.))
                        .pt_2()
                        .when(has_bars, |chart| {
                            chart
                                .child(guide(0.5, 0.65, max_label))
                                .child(guide(3.75, 0.5, mid_label))
                        })
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .border_t_1()
                                .border_color(border),
                        )
                        .child(chart_body),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_parts_splits_value_and_unit() {
        assert_eq!(rate_parts(0), ("0".into(), "B/s"));
        assert_eq!(rate_parts(512 * 1024), ("512".into(), "KiB/s"));
        assert_eq!(
            rate_parts((83.8 * MIB).round() as u64),
            ("83.8".into(), "MiB/s")
        );
        assert_eq!(
            rate_parts((1.5 * GIB).round() as u64),
            ("1.5".into(), "GiB/s")
        );
    }

    #[test]
    fn chart_scale_rounds_ceiling_cleanly() {
        let (ceil, max_lbl, mid_lbl, unit) = chart_scale((112.4 * MIB).round() as u64);
        assert_eq!(
            (max_lbl.as_str(), mid_lbl.as_str(), unit),
            ("120", "60", "MiB/s")
        );
        assert!(ceil >= (112.4 * MIB).round() as u64);

        let (_, max_small, mid_small, unit_small) = chart_scale((83.8 * MIB).round() as u64);
        assert_eq!(
            (max_small.as_str(), mid_small.as_str(), unit_small),
            ("100", "50", "MiB/s")
        );

        // Exact 1 MiB/s and 5 MiB/s must yield distinct, exact halved guide labels.
        let (_, max_one, mid_one, _) = chart_scale(MIB as u64);
        assert_eq!((max_one.as_str(), mid_one.as_str()), ("2", "1"));
        let (_, max_five, mid_five, _) = chart_scale((5.0 * MIB) as u64);
        assert_eq!((max_five.as_str(), mid_five.as_str()), ("6", "3"));

        // GiB/s speeds use GiB/s axis units matching rate_parts.
        let (ceil_gib, max_gib, mid_gib, unit_gib) = chart_scale((1.5 * GIB).round() as u64);
        assert_eq!(
            (max_gib.as_str(), mid_gib.as_str(), unit_gib),
            ("2", "1", "GiB/s")
        );
        assert!(ceil_gib >= (1.5 * GIB).round() as u64);
    }

    #[test]
    fn bar_opacity_brightens_monotonically_to_full() {
        assert_eq!(bar_opacity(0, 1), 1.0);
        let first = bar_opacity(0, 32);
        let mid = bar_opacity(15, 32);
        let last = bar_opacity(31, 32);
        assert!((first - 0.22).abs() < 0.01);
        assert!(mid > first && mid < last);
        assert!((last - 1.0).abs() < 0.01);
    }
}
