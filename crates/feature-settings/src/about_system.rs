//! Unified Settings -> About & System view: identity and updates, scannable
//! hardware/display/tool diagnostics, help and feedback, and collapsible
//! third-party software notices.

mod draft;
mod sysinfo_cards;
mod sysinfo_format;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, ClipboardItem, Context, Div, ElementId, Entity,
    Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, rems,
};
use irori_runtime::sysinfo::{self, SystemInfo};
use irori_services::displays::DisplayReport;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible, visible_size};
use irori_ui::theme::UiColors;

use crate::app_update::AppUpdatePanel;
use crate::feedback::{self, Feedback};
use crate::widgets::{
    CAPSULE_RADIUS, disclosure_row, group_panel, neutral_pill_tag, semantic_pill_tag,
};

/// Outer collapsed rail (`4.25 rem`) + settings nav (`15.0 rem`) + content padding (`2.5 rem`).
const PANEL_CHROME_REM: f32 = 21.75;
/// Minimum usable panel width before multi-column grids collapse cleanly to 1 column
/// (collapses on Steam Deck `1280x800` at ~47-49 rem, stays 2-col on `1440x900` / `16:9` / `21:9`).
const TWO_COL_MIN_USABLE_REM: f32 = 52.0;

const CREDITS: [(&str, bool, &str); 8] = [
    ("settings.about.credit_gpui", true, "Apache-2.0"),
    ("settings.about.credit_lucide", true, "ISC"),
    ("settings.about.credit_themes", true, "Apache-2.0"),
    ("legendary, gogdl, nile", false, "GPL-3.0"),
    ("comet", false, "Apache-2.0"),
    ("umu-launcher", false, "GPL-3.0"),
    (
        "settings.about.credit_recomplauncher",
        true,
        "recomplauncher.com",
    ),
    ("settings.about.credit_quiver", true, "quiverlauncher.com"),
];

/// Unified About & System panel rendered by `SettingsSection::About`.
pub(crate) struct AboutSystemPanel {
    app_update: Entity<AppUpdatePanel>,
    pub(super) info: Option<Arc<SystemInfo>>,
    pub(super) displays: Option<Arc<DisplayReport>>,
    pub(super) loading: bool,
    probing_vulkan: bool,
    load_gen: u64,
    pub(crate) copied_sysinfo: bool,
    copy_reset: Option<Task<()>>,
    pub(super) pci_expanded: bool,
    pub(super) modes_expanded: HashSet<usize>,
    credits_expanded: bool,
    tools_expanded: bool,
    reporting: bool,
}

impl AboutSystemPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            app_update: cx.new(AppUpdatePanel::new),
            info: None,
            displays: None,
            loading: false,
            probing_vulkan: false,
            load_gen: 0,
            copied_sysinfo: false,
            copy_reset: None,
            pci_expanded: false,
            modes_expanded: HashSet::new(),
            credits_expanded: false,
            tools_expanded: false,
            reporting: false,
        }
    }

    /// Load system and display facts the first time the section opens.
    pub(crate) fn ensure_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.info.is_none() && !self.loading {
            self.load_sysinfo(false, window, cx);
        }
    }

    pub(super) fn load_sysinfo(
        &mut self,
        refresh: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.load_gen = self.load_gen.wrapping_add(1);
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            Ok(tokio::join!(sysinfo::get(refresh), b.hw.displays(refresh)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (info, displays) = task.await.ok().unzip();
            let _ = this.update(cx, |this, cx| {
                (this.loading, this.info, this.displays) = (false, info, displays);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn copy_sysinfo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = &self.info else { return };
        let initial_text = format_sysinfo_report(info, self.displays.as_deref());
        // Write synchronously inside the click handler so Wayland compositors
        // always receive a live input-gesture serial for clipboard ownership.
        cx.write_to_clipboard(ClipboardItem::new_string(initial_text.clone()));
        self.copied_sysinfo = true;
        cx.notify();
        self.copy_reset = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                (this.copied_sysinfo, this.copy_reset) = (false, None);
                cx.notify();
            });
        }));

        if cfg!(target_os = "linux")
            && info.vulkan.available()
            && !sysinfo::has_probed_vulkan_details()
            && !self.probing_vulkan
        {
            self.probing_vulkan = true;
            let load_gen = self.load_gen;
            let task = irori_ui::run(cx, async move { Ok(sysinfo::probe_vulkan_details().await) });
            cx.spawn_in(window, async move |this, cx| {
                let res = task.await;
                if let Err(e) = this.update_in(cx, |this, window, cx| {
                    this.probing_vulkan = false;
                    if this.load_gen == load_gen
                        && let Ok(enriched) = res
                    {
                        this.info = Some(enriched.clone());
                        if window.is_window_active()
                            && cx
                                .read_from_clipboard()
                                .and_then(|item| item.text())
                                .as_deref()
                                == Some(initial_text.as_str())
                        {
                            let enriched_text =
                                format_sysinfo_report(&enriched, this.displays.as_deref());
                            if enriched_text != initial_text {
                                cx.write_to_clipboard(ClipboardItem::new_string(enriched_text));
                            }
                        }
                        cx.notify();
                    }
                }) {
                    tracing::debug!("AboutSystemPanel dropped before Vulkan detail probe: {e:#}");
                }
            })
            .detach();
        }
    }

    fn open_feedback(&mut self, way: Feedback, window: &mut Window, cx: &mut Context<Self>) {
        if way == Feedback::Report {
            if self.reporting {
                return;
            }
            self.reporting = true;
            cx.notify();
        }
        let task = feedback::prepare(way, window, cx, move |label, body, window, cx| {
            draft::edit(way, label, body, window, cx);
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                this.reporting = false;
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn show_sysinfo_for_test(
        &mut self,
        info: Arc<SystemInfo>,
        displays: Arc<DisplayReport>,
        cx: &mut Context<Self>,
    ) {
        (self.info, self.displays, self.loading) = (Some(info), Some(displays), false);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn expand_disclosures_for_test(&mut self, cx: &mut Context<Self>) {
        (self.pci_expanded, self.credits_expanded) = (true, true);
        self.tools_expanded = true;
        self.modes_expanded.insert(0);
        cx.notify();
    }

    fn render_feedback_section(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let onboarding_btn = |id, key, on_click: fn(&ClickEvent, &mut Window, &mut App)| {
            Button::new(id)
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .label(t(key))
                .on_click(on_click)
                .into_any_element()
        };
        let onboarding = bordered_two_col(
            [
                onboarding_item(
                    IconName::Sparkles,
                    "settings.about.getting_started",
                    "settings.about.getting_started_help",
                    onboarding_btn(
                        "about-getting-started",
                        "settings.about.feedback.open",
                        |_, w, cx| irori_ui::hooks::open_getting_started(w, cx),
                    ),
                    cx,
                ),
                onboarding_item(
                    IconName::Compass,
                    "settings.about.tour",
                    "settings.about.tour_help",
                    onboarding_btn("about-tour", "settings.about.tour_start", |_, w, cx| {
                        irori_ui_dialogs::tour::start(w, cx)
                    }),
                    cx,
                ),
            ],
            narrow,
            c.hairline,
            cx,
        );

        let report_tile = v_flex()
            .min_w_0()
            .justify_between()
            .gap_2p5()
            .px_4()
            .py_3()
            .child(tile_lead(
                Feedback::Report.icon(),
                TileTone::Primary,
                Feedback::Report.label_key(),
                Feedback::Report.help_key(),
                cx,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .pl(rems(2.75))
                    .child(
                        Button::new("feedback-settings.about.feedback.report")
                            .debug_selector(|| "about-report".into())
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::ExternalLink)
                            .label(t("settings.about.feedback.report_open"))
                            .loading(self.reporting)
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.open_feedback(Feedback::Report, w, cx)
                            })),
                    )
                    .child(
                        Button::new("about-open-logs")
                            .debug_selector(|| "about-logs".into())
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::ScrollText)
                            .label(t("settings.about.view_logs"))
                            .on_click(|_, _, cx| {
                                irori_ui::navigate(irori_ui::Route::Settings("logs".into()), cx)
                            }),
                    ),
            );

        let other_tiles = [Feedback::Idea, Feedback::Question, Feedback::KnownIssues]
            .into_iter()
            .map(|way| {
                let id = ElementId::Name(format!("feedback-{}", way.label_key()).into());
                div().min_w_0().flex().child(
                    h_flex()
                        .id(id)
                        .debug_selector(move || way.label_key().into())
                        .keyboard_focusable(cx)
                        .size_full()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, w, cx| this.open_feedback(way, w, cx)))
                        .child(tile_lead(
                            way.icon(),
                            TileTone::Neutral,
                            way.label_key(),
                            way.help_key(),
                            cx,
                        ))
                        .child(
                            Icon::new(IconName::ExternalLink)
                                .small()
                                .flex_shrink_0()
                                .text_color(c.muted),
                        ),
                )
            });

        v_flex()
            .gap_2p5()
            .pt_2()
            .child(irori_ui::style::caption(
                t("settings.about.feedback.title"),
                cx,
            ))
            .child(bordered_two_col(
                std::iter::once(report_tile).chain(other_tiles),
                narrow,
                c.hairline,
                cx,
            ))
            .child(onboarding)
            .into_any_element()
    }

    fn render_credits_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let (bdr, open, chip_bg) = (
            UiColors::of(cx).hairline,
            self.credits_expanded,
            inset_bg(cx),
        );
        let count_tag = t_args(
            "settings.about.credits_count_other",
            &[("count", &CREDITS.len().to_string())],
        );
        let header = disclosure_row(
            "about-credits-toggle",
            Some(IconName::Layers),
            t("settings.about.third_party"),
            Some(count_tag),
            open,
            cx,
            cx.listener(|this, _, _, cx| {
                this.credits_expanded = !this.credits_expanded;
                cx.notify();
            }),
        );

        let mut box_ = Collapsible::new().w_full().open(open).child(header);
        if open {
            let chips = CREDITS.into_iter().map(|(lbl, is_key, lic)| {
                let name: SharedString = if is_key { t(lbl) } else { lbl.into() };
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded_full()
                    .bg(chip_bg)
                    .border_1()
                    .border_color(bdr)
                    .child(div().text_sm().font_medium().child(name))
                    .child(mono_xs(lic, cx).flex_shrink_0())
            });
            box_ = box_.content(irori_ui::motion::fade_in(
                "about-credits-content",
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(bdr)
                    .children(chips),
            ));
        }
        group_panel(cx)
            .debug_selector(|| "about-credits".into())
            .child(box_)
            .into_any_element()
    }
}

impl Render for AboutSystemPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let usable_rem =
            (visible_size(window).width / window.rem_size() - PANEL_CHROME_REM).max(0.);
        let narrow = usable_rem < TWO_COL_MIN_USABLE_REM;
        v_flex()
            .w_full()
            .gap_3()
            .child(self.app_update.clone())
            .child(self.render_system_section(narrow, cx))
    }
}

pub(crate) fn format_sysinfo_report(info: &SystemInfo, displays: Option<&DisplayReport>) -> String {
    let mut text = sysinfo::format(info);
    irori_services::DiagnosticEnv::current().annotate_sysinfo(&mut text, &info.software.irori);
    if let Some(displays) = displays {
        text.push('\n');
        text.push_str(&irori_services::displays::format(displays));
    }
    text
}

pub(super) fn inset_bg(cx: &App) -> Hsla {
    let th = cx.theme();
    th.background
        .opacity(if th.mode.is_dark() { 0.65 } else { 0.72 })
}

pub(super) fn action_btn(id: impl Into<ElementId>, icon: IconName, key: &str) -> Button {
    Button::new(id)
        .small()
        .rounded(CAPSULE_RADIUS)
        .icon(icon)
        .label(t(key))
}
pub(super) fn muted_tag(label: impl Into<SharedString>, cx: &App) -> Div {
    neutral_pill_tag(label, cx)
}
pub(super) fn info_tag(label: impl Into<SharedString>, cx: &App) -> Div {
    semantic_pill_tag(label, cx.theme().info, cx)
}
pub(super) fn xs_muted(text: impl IntoElement, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
pub(super) fn mono_xs(text: impl IntoElement, cx: &App) -> Div {
    let th = cx.theme();
    div()
        .text_xs()
        .font_family(th.mono_font_family.clone())
        .text_color(th.muted_foreground)
        .truncate()
        .child(text)
}
pub(super) fn trunc_sm(text: impl IntoElement) -> Div {
    div().min_w_0().text_sm().truncate().child(text)
}
pub(super) fn row_between() -> Div {
    h_flex().items_center().justify_between().gap_2()
}
pub(super) fn split_row() -> Div {
    row_between().flex_wrap()
}
pub(super) fn two_col_grid(narrow: bool) -> Div {
    div().grid().grid_cols(if narrow { 1 } else { 2 }).w_full()
}

pub(super) fn disclosure_toggle(
    id: impl Into<ElementId>,
    open: bool,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let icon = if open {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    };
    h_flex().child(
        Button::new(id)
            .ghost()
            .xsmall()
            .compact()
            .rounded(CAPSULE_RADIUS)
            .icon(icon)
            .label(label)
            .on_click(on_click),
    )
}

fn bordered_two_col(
    tiles: impl IntoIterator<Item = Div>,
    narrow: bool,
    bdr: Hsla,
    cx: &App,
) -> Div {
    group_panel(cx).child(
        two_col_grid(narrow).children(tiles.into_iter().enumerate().map(|(i, tile)| {
            if narrow {
                tile.when(i > 0, |d| d.border_t_1().border_color(bdr))
            } else {
                tile.when(i % 2 == 1, |d| d.border_l_1().border_color(bdr))
                    .when(i >= 2, |d| d.border_t_1().border_color(bdr))
            }
        })),
    )
}

#[derive(Clone, Copy)]
enum TileTone {
    Primary,
    Info,
    Neutral,
}

fn tile_lead(icon: IconName, tone: TileTone, title_key: &str, help_key: &str, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let (fg, bg, bdr) = match tone {
        TileTone::Primary => (
            legible(c.primary, &[c.secondary], ICON_CONTRAST, cx),
            c.primary.opacity(0.14),
            None,
        ),
        TileTone::Info => (
            legible(c.info, &[c.secondary], ICON_CONTRAST, cx),
            c.info.opacity(0.14),
            None,
        ),
        TileTone::Neutral => (c.muted, inset_bg(cx), Some(c.hairline)),
    };
    let title = if matches!(tone, TileTone::Primary) {
        trunc_sm(t(title_key)).font_semibold()
    } else {
        trunc_sm(t(title_key)).font_medium()
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .items_start()
        .gap_3()
        .child(
            h_flex()
                .flex_none()
                .size_8()
                .rounded_full()
                .bg(bg)
                .when_some(bdr, |d, color| d.border_1().border_color(color))
                .items_center()
                .justify_center()
                .child(Icon::new(icon).small().text_color(fg)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(title)
                .child(xs_muted(t(help_key), cx)),
        )
}

fn onboarding_item(
    icon: IconName,
    title_key: &str,
    help_key: &str,
    trailing: AnyElement,
    cx: &App,
) -> Div {
    row_between()
        .min_w_0()
        .gap_3()
        .px_4()
        .py_3()
        .child(tile_lead(icon, TileTone::Info, title_key, help_key, cx))
        .child(div().flex_shrink_0().child(trailing))
}

#[cfg(test)]
mod tests;
