//! System & environment cards for `AboutSystemPanel`: CPU, memory bar,
//! cleaned GPU summary with expandable PCI metadata, OS/session badges,
//! structured display rows with expandable modes, and gaming tool readiness.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, relative, rems,
};
use irori_runtime::sysinfo::{GpuInfo, SteamDeckModel, SystemInfo, VulkanInfo};
use irori_services::displays::{Display, DisplayReport};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::sysinfo_format::{
    ToolStatus, clean_cpu_model, clean_gpu_name, gpu_driver, host_gaming_tools, memory_percent,
};
use super::{
    AboutSystemPanel, action_btn, disclosure_toggle, info_tag, inset_bg, mono_xs, muted_tag,
    row_between, split_row, trunc_sm, xs_muted,
};
use crate::displays::{CapabilityTone, hdr_badge, mode_compact, mode_size_entries, vrr_badge};
use crate::widgets::{disclosure_row, group_panel, muted, semantic_pill_tag};

impl AboutSystemPanel {
    pub(super) fn render_system_section(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let (copy_icon, copy_key) = if self.copied_sysinfo {
            (IconName::Check, "settings.common.copied")
        } else {
            (IconName::Copy, "settings.about.copy_system_info")
        };
        let on_refresh = cx.listener(|this, _, w, cx| this.load_sysinfo(true, w, cx));
        let on_copy = cx.listener(|this, _, w, cx| this.copy_sysinfo(w, cx));
        let refresh = action_btn(
            "sysinfo-refresh",
            IconName::RefreshCw,
            "settings.common.refresh",
        )
        .debug_selector(|| "sysinfo-refresh".into())
        .ghost()
        .loading(self.loading)
        .on_click(on_refresh);
        let copy = action_btn("sysinfo-copy", copy_icon, copy_key)
            .debug_selector(|| "sysinfo-copy".into())
            .outline()
            .disabled(self.info.is_none())
            .on_click(on_copy);
        let header = split_row()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .font_semibold()
                    .child(
                        Icon::new(IconName::Cpu)
                            .small()
                            .text_color(cx.theme().primary),
                    )
                    .child(t("settings.about.system_section")),
            )
            .child(h_flex().gap_2().flex_wrap().child(refresh).child(copy));

        let Some(info) = &self.info else {
            let key = if self.loading {
                "settings.sysinfo.loading"
            } else {
                "settings.sysinfo.unavailable"
            };
            return v_flex()
                .gap_2()
                .child(header)
                .child(group_panel(cx).px_4().py_3().child(muted(t(key), cx)))
                .child(self.render_feedback_section(narrow, cx))
                .child(self.render_credits_section(cx))
                .into_any_element();
        };

        let show_gpu = !info.gpus.is_empty() || cfg!(target_os = "linux");
        let multi_gpu = info.gpus.len() > 1;
        let tools = host_gaming_tools(&info.software);
        let left = v_flex()
            .min_w_0()
            .gap_2p5()
            .child(header)
            .child(render_os_card(info, cx))
            .child(render_cpu_card(info, cx))
            .child(render_memory_card(info, cx))
            .when(!tools.is_empty(), |d| {
                d.child(render_tools_card(&tools, self.tools_expanded, cx))
            });
        let right = v_flex()
            .min_w_0()
            .gap_2p5()
            .debug_selector(|| "about-graphics-column".into())
            .child(
                h_flex()
                    .gap_2()
                    .font_semibold()
                    .py_1()
                    .child(
                        Icon::new(IconName::Monitor)
                            .small()
                            .text_color(cx.theme().primary),
                    )
                    .child(t("settings.about.graphics_displays")),
            )
            .when(show_gpu, |d| {
                d.child(self.render_graphics_card(info, multi_gpu, cx))
            })
            .when_some(self.displays.as_ref(), |c, d| {
                c.child(self.render_displays_card(d, cx))
            });
        let help = self.render_feedback_section(narrow, cx);
        let credits = self.render_credits_section(cx);
        if narrow {
            v_flex()
                .w_full()
                .gap_3()
                .child(left.w_full())
                .child(right.w_full())
                .child(help)
                .child(credits)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .child(left.flex_1())
                        .child(right.flex_1().child(credits)),
                )
                .child(help)
                .into_any_element()
        }
    }

    fn render_graphics_card(
        &self,
        info: &SystemInfo,
        multi_gpu: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = if multi_gpu {
            t_args(
                "settings.sysinfo.graphics_count",
                &[("count", &info.gpus.len().to_string())],
            )
        } else {
            t("settings.sysinfo.graphics")
        };
        let mut tags = wrap_row();
        if !multi_gpu && let Some(gpu) = info.gpus.first() {
            tags = tags.child(muted_tag(gpu_driver(gpu), cx));
        }
        if cfg!(target_os = "linux") {
            tags = tags.child(vulkan_tag(&info.vulkan, cx));
        }

        let gpu_list = if info.gpus.is_empty() {
            v_flex().child(muted(t("settings.sysinfo.unavailable"), cx))
        } else {
            let rows: Vec<Div> = info
                .gpus
                .iter()
                .enumerate()
                .map(|(i, g)| render_gpu_entry(i, g, multi_gpu, self.pci_expanded, cx))
                .collect();
            v_flex().gap_2().children(rows)
        };
        let pci_toggle = (!info.gpus.is_empty()).then(|| {
            let key = if self.pci_expanded {
                "settings.sysinfo.pci_hide"
            } else {
                "settings.sysinfo.pci_show"
            };
            disclosure_toggle(
                "sysinfo-pci-toggle",
                self.pci_expanded,
                t(key),
                cx.listener(|this, _, _, cx| {
                    this.pci_expanded = !this.pci_expanded;
                    cx.notify();
                }),
            )
        });
        spec_card(cx)
            .child(spec_header(IconName::Gpu, title, tags, cx))
            .child(gpu_list)
            .children(pci_toggle)
    }

    fn render_displays_card(&self, report: &DisplayReport, cx: &mut Context<Self>) -> AnyElement {
        if report.displays.is_empty() {
            let hdr = spec_header(
                IconName::Monitor,
                t("settings.display.section"),
                muted(t("settings.display.none"), cx),
                cx,
            );
            return group_panel(cx).px_4().py_3().child(hdr).into_any_element();
        }
        let count = report.displays.len();
        let several = count > 1;
        let count_lbl = if count == 1 {
            t("settings.display.count_one")
        } else {
            t_args(
                "settings.display.count_other",
                &[("count", &count.to_string())],
            )
        };
        let header = card_band_header(
            IconName::Monitor,
            t("settings.display.section"),
            muted_tag(count_lbl, cx),
            cx,
        );
        let rows: Vec<AnyElement> = report
            .displays
            .iter()
            .enumerate()
            .map(|(i, d)| self.render_display_row(i, d, several, report.lists_modes, cx))
            .collect();
        group_panel(cx)
            .child(header)
            .children(rows)
            .into_any_element()
    }

    fn render_display_row(
        &self,
        ix: usize,
        d: &Display,
        several: bool,
        lists_modes: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let name = d.label();
        let mode_chip = if !d.enabled {
            t("settings.display.off")
        } else {
            d.current
                .as_ref()
                .map(mode_compact)
                .unwrap_or_else(|| t("settings.display.mode_unknown"))
        };
        let mut chips = wrap_row().child(muted_tag(mode_chip, cx));
        for (lbl, tone) in [hdr_badge(d), vrr_badge(d)].into_iter().flatten() {
            chips = chips.child(match tone {
                CapabilityTone::Active => semantic_pill_tag(lbl, c.success, cx),
                CapabilityTone::Capable => info_tag(lbl, cx),
                CapabilityTone::Muted => muted_tag(lbl, cx),
            });
        }
        let title = wrap_row()
            .gap_2()
            .min_w_0()
            .child(spec_value(if name.is_empty() {
                t("settings.display.label")
            } else {
                name.into()
            }))
            .when(d.name.is_some() && !d.connector.is_empty(), |r| {
                r.child(muted_tag(d.connector.clone(), cx))
            })
            .when(several && d.primary, |r| {
                r.child(info_tag(t("settings.display.main_short"), cx))
            });

        let modes = (lists_modes && !d.modes.is_empty())
            .then(|| mode_size_entries(d))
            .filter(|e| !e.is_empty())
            .map(|e| self.render_modes_disclosure(ix, e, cx));
        v_flex()
            .px_4()
            .py_3()
            .gap_2()
            .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
            .child(split_row().child(title).child(chips))
            .children(modes)
            .into_any_element()
    }

    fn render_modes_disclosure(
        &self,
        ix: usize,
        entries: Vec<(SharedString, SharedString, bool)>,
        cx: &mut Context<Self>,
    ) -> Collapsible {
        let open = self.modes_expanded.contains(&ix);
        let label = match (open, entries.len()) {
            (true, _) => t("settings.display.modes_hide"),
            (false, 1) => t("settings.display.modes_show_one"),
            (false, n) => t_args(
                "settings.display.modes_show_other",
                &[("count", &n.to_string())],
            ),
        };
        let click = cx.listener(move |this, _, _, cx| {
            if !this.modes_expanded.remove(&ix) {
                this.modes_expanded.insert(ix);
            }
            cx.notify();
        });
        let trigger = disclosure_toggle(("display-modes-toggle", ix), open, label, click);
        let mut box_ = Collapsible::new().w_full().open(open).child(trigger);
        if open {
            let c = UiColors::of(cx);
            let primary_fg = legible(c.primary, &[c.secondary, c.muted_bg], TEXT_CONTRAST, cx);
            let cur_lbl = t("settings.display.current_mode");
            let cells = entries.into_iter().map(|(res, hz, cur)| {
                let (bg, bdr) = if cur {
                    (c.primary.opacity(0.10), Some(c.primary.opacity(0.40)))
                } else {
                    (inset_bg(cx), Some(c.hairline))
                };
                inset_box(bg, bdr, cx)
                    .min_w_0()
                    .child(
                        row_between()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .child(res),
                            )
                            .when(cur, |r| {
                                r.child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(primary_fg)
                                        .flex_shrink_0()
                                        .child(cur_lbl.clone()),
                                )
                            }),
                    )
                    .when(!hz.is_empty(), |c| c.child(mono_xs(hz, cx)))
            });
            box_ = box_.content(irori_ui::motion::fade_in(
                ("display-modes-content", ix),
                v_flex().w_full().gap_1p5().pt_1p5().children(cells),
            ));
        }
        box_
    }
}

fn vulkan_tag(vk: &VulkanInfo, cx: &App) -> Div {
    if !vk.available() {
        return semantic_pill_tag(
            format!("Vulkan · {}", t("settings.sysinfo.not_available")),
            cx.theme().warning,
            cx,
        );
    }
    let version = vk
        .instance_version
        .as_deref()
        .or(vk.icd_api_version.as_deref());
    let lbl: SharedString = match version {
        Some(v) => format!("Vulkan {v}").into(),
        None => format!("Vulkan · {}", t("settings.sysinfo.available")).into(),
    };
    muted_tag(lbl, cx)
}

fn render_cpu_card(info: &SystemInfo, cx: &App) -> Div {
    let threads = if info.cpu.cores == 1 {
        t("settings.sysinfo.threads_one")
    } else {
        t_args(
            "settings.sysinfo.threads_other",
            &[("count", &info.cpu.cores.to_string())],
        )
    };
    let name = clean_cpu_model(&info.cpu.model);
    let title = if name.is_empty() {
        "-".to_string()
    } else {
        name
    };
    spec_card(cx)
        .child(spec_header(
            IconName::Cpu,
            t("settings.sysinfo.cpu"),
            muted_tag(threads, cx),
            cx,
        ))
        .child(spec_value(title))
}

fn render_memory_card(info: &SystemInfo, cx: &App) -> Div {
    let th = cx.theme();
    let (pct, ratio) = memory_percent(info.memory.used, info.memory.total);
    let used = irori_core::util::format_bytes(info.memory.used);
    let total = irori_core::util::format_bytes(info.memory.total);
    let pct_tag = (info.memory.total > 0).then(|| {
        muted_tag(
            t_args(
                "settings.sysinfo.memory_percent",
                &[("percent", &pct.to_string())],
            ),
            cx,
        )
    });
    let bar = (info.memory.total > 0).then(|| {
        let fill = div()
            .h_full()
            .w(relative(ratio))
            .rounded_full()
            .bg(th.primary);
        div()
            .w_full()
            .h(rems(0.35))
            .rounded_full()
            .bg(irori_ui::surface::hairline_strong(cx))
            .overflow_hidden()
            .child(fill)
    });
    let hdr = spec_header(
        IconName::MemoryStick,
        t("settings.sysinfo.memory"),
        h_flex().children(pct_tag),
        cx,
    );
    let val = t_args(
        "settings.sysinfo.memory_value",
        &[("used", &used), ("total", &total)],
    );
    spec_card(cx)
        .child(hdr)
        .child(spec_value(val))
        .children(bar)
}

fn render_gpu_entry(
    ix: usize,
    gpu: &GpuInfo,
    multi_gpu: bool,
    pci_expanded: bool,
    cx: &App,
) -> Div {
    let c = UiColors::of(cx);
    let row = split_row()
        .child(spec_value(clean_gpu_name(gpu)).flex_1())
        .when(multi_gpu, |r| {
            r.child(
                h_flex()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when(gpu.boot_vga, |t_| {
                        t_.child(info_tag(t("settings.sysinfo.gpu_primary"), cx))
                    })
                    .child(muted_tag(gpu_driver(gpu), cx)),
            )
        });
    let pci = pci_expanded.then(|| {
        let raw_name = match (&gpu.vendor_name, &gpu.device_name) {
            (Some(v), Some(d)) => format!("{v} {d}"),
            (None, Some(d)) => d.clone(),
            (Some(v), None) => v.clone(),
            (None, None) => format!("PCI {}:{}", gpu.vendor_id, gpu.device_id),
        };
        let meta = [
            (!gpu.slot.is_empty()).then(|| format!("Slot {}", gpu.slot)),
            (!gpu.device_id.is_empty() || !gpu.vendor_id.is_empty())
                .then(|| format!("D={} V={}", gpu.device_id, gpu.vendor_id)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        inset_box(inset_bg(cx), Some(c.hairline), cx)
            .font_family(cx.theme().mono_font_family.clone())
            .text_xs()
            .text_color(c.muted)
            .child(raw_name)
            .when(!meta.is_empty(), |b| b.child(meta))
    });
    v_flex()
        .gap_1()
        .when(ix > 0, |d| d.pt_2().border_t_1().border_color(c.hairline))
        .child(row)
        .children(pci)
}

fn render_tools_card(
    tools: &[ToolStatus],
    open: bool,
    cx: &mut Context<AboutSystemPanel>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let cols = tools.len().clamp(1, 2);
    let (ready, total) = (
        tools.iter().filter(|tool| tool.installed).count(),
        tools.len(),
    );
    let ready_lbl = t_args(
        "settings.sysinfo.tools_ready",
        &[("ready", &ready.to_string()), ("total", &total.to_string())],
    );
    let header = disclosure_row(
        "about-tools-toggle",
        Some(IconName::Gamepad2),
        t("settings.sysinfo.gaming_tools"),
        Some(ready_lbl),
        open,
        cx,
        cx.listener(|this, _, _, cx| {
            this.tools_expanded = !this.tools_expanded;
            cx.notify();
        }),
    );
    let panel = group_panel(cx).child(
        div()
            .w_full()
            .debug_selector(|| "about-tools-summary".into())
            .child(header),
    );
    if !open {
        return panel.into_any_element();
    }
    let installed = t("settings.sysinfo.installed");
    let missing = t("settings.sysinfo.not_installed");
    let missing_bg = c.bg.opacity(if cx.theme().mode.is_dark() {
        0.38
    } else {
        0.44
    });
    let cells = tools.iter().enumerate().map(|(ix, tool)| {
        let ok = tool.installed;
        let dot = div()
            .flex_none()
            .size_2()
            .rounded_full()
            .when(ok, |d| d.bg(c.success))
            .when(!ok, |d| d.border_1().border_color(c.muted));
        let detail = if !ok {
            xs_muted(missing.clone(), cx).truncate()
        } else if let Some(ver) = &tool.version {
            mono_xs(ver.clone(), cx)
        } else {
            xs_muted(installed.clone(), cx).truncate()
        };
        let is_odd_tail = cols == 2 && total % 2 == 1 && ix + 1 == total;
        v_flex()
            .min_w_0()
            .gap_1()
            .px_3()
            .py_2p5()
            .when(!ok, |el| el.bg(missing_bg))
            .when(ix % cols > 0, |el| el.border_l_1().border_color(c.hairline))
            .when(ix >= cols, |el| el.border_t_1().border_color(c.hairline))
            .when(is_odd_tail, |el| el.col_span(2))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(dot)
                    .child(
                        trunc_sm(tool.name)
                            .font_medium()
                            .when(!ok, |d| d.text_color(c.muted)),
                    ),
            )
            .child(detail.pl_3p5())
            .when_some(tool.source.as_ref(), |el, src| {
                el.child(
                    h_flex()
                        .min_w_0()
                        .pl_3p5()
                        .child(muted_tag(src.clone(), cx)),
                )
            })
    });
    panel
        .child(
            div()
                .debug_selector(|| "about-tools-body".into())
                .border_t_1()
                .border_color(c.hairline)
                .grid()
                .grid_cols(cols as u16)
                .w_full()
                .children(cells),
        )
        .into_any_element()
}

fn render_os_card(info: &SystemInfo, cx: &App) -> Div {
    let os_title = match &info.os.version {
        Some(v) if !v.trim().is_empty() => format!("{} {}", info.os.name, v.trim()),
        _ => info.os.name.clone(),
    };
    let mut tags = wrap_row();
    if cfg!(target_os = "linux") {
        let extras = [info.desktop.as_deref(), info.session_type.as_deref()];
        for val in extras.into_iter().flatten().filter(|s| !s.is_empty()) {
            tags = tags.child(muted_tag(val.to_string(), cx));
        }
        if let Some((model, _)) = info.steam_deck {
            let key = match model {
                SteamDeckModel::Lcd => "settings.sysinfo.steam_deck_lcd",
                SteamDeckModel::Oled => "settings.sysinfo.steam_deck_oled",
            };
            tags = tags.child(info_tag(t(key), cx));
        }
    }
    let kernel = (!info.os.kernel.is_empty()).then(|| {
        mono_xs(
            t_args(
                "settings.sysinfo.kernel_value",
                &[("kernel", &info.os.kernel)],
            ),
            cx,
        )
    });
    spec_card(cx)
        .child(spec_header(
            IconName::Terminal,
            t("settings.sysinfo.os"),
            tags,
            cx,
        ))
        .child(spec_value(os_title))
        .children(kernel)
}

fn card_band_header(icon: IconName, label: SharedString, right: impl IntoElement, cx: &App) -> Div {
    let c = UiColors::of(cx);
    spec_header(icon, label, right, cx)
        .px_4()
        .py_2()
        .bg(c.bg.opacity(if cx.theme().mode.is_dark() {
            0.42
        } else {
            0.52
        }))
        .border_b_1()
        .border_color(c.hairline)
}
fn wrap_row() -> Div {
    h_flex().flex_wrap().items_center().gap_1p5()
}
fn inset_box(bg: Hsla, bdr: Option<Hsla>, cx: &App) -> Div {
    v_flex()
        .gap_0p5()
        .px_2p5()
        .py_1p5()
        .rounded(cx.theme().radius)
        .bg(bg)
        .when_some(bdr, |d, color| d.border_1().border_color(color))
}
fn spec_card(cx: &App) -> Div {
    group_panel(cx).min_w_0().gap_1p5().px_3p5().py_3()
}
fn spec_value(text: impl IntoElement) -> Div {
    div().text_sm().font_semibold().min_w_0().child(text)
}
fn spec_header(icon: IconName, label: SharedString, right: impl IntoElement, cx: &App) -> Div {
    let fg = cx.theme().muted_foreground;
    let kicker = h_flex()
        .items_center()
        .gap_1p5()
        .child(Icon::new(icon).xsmall().text_color(fg))
        .child(irori_ui::style::caption(label, cx));
    split_row().child(kicker).child(right)
}
