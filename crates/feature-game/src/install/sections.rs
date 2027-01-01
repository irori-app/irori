//! Body section renderers for [`InstallSheet`]: notices, install location,
//! optional components, and DLCs. Collapsible advanced options live in
//! [`super::options`].

use std::collections::BTreeSet;
use std::path::Path;

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, alert::Alert, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement, Role,
    SharedString, Styled, div, px, relative, rems,
};
use irori_core::{InstallInfo, util::format_bytes};
use irori_extras::anticheat::InstallGate;
use irori_ui::components::Placeholder;
use irori_ui::components::{Pill, capsule_input_shell, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::{InstallSheet, nothing_to_install_text};
use crate::hooks::AnticheatStatus;
use crate::load::Load;
use crate::sizes::{
    DiskSpace, DiskVerdict, bar_summary, disk_bar_fractions, drive_label, same_dir,
};
use crate::state::is_unsupported_third_party;

fn cap_btn(id: &'static str, label: SharedString) -> Button {
    Button::new(id).small().rounded_full().label(label)
}

fn card_heading(icon: IconName, title: SharedString, c: UiColors) -> gpui_kit::Div {
    h_flex()
        .items_center()
        .gap_2()
        .child(Icon::new(icon).small().text_color(c.muted))
        .child(div().text_sm().font_semibold().child(title))
}

/// Shared card layout for checkbox lists (optional SDL components and DLCs)
/// using [`divided_stack`].
fn checkbox_list_card(
    icon: IconName,
    title: SharedString,
    selected_count: usize,
    total_count: usize,
    header_trailing: Option<AnyElement>,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    InstallSheet::card(cx)
        .child(
            h_flex()
                .w_full()
                .px_3p5()
                .py_2p5()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .border_b_1()
                .border_color(c.border)
                .child(card_heading(icon, title, c).child(Pill::neutral(
                    format!("{selected_count} / {total_count}").into(),
                )))
                .children(header_trailing),
        )
        .child(divided_stack(rows, cx))
        .into_any_element()
}

fn checkbox_row(checkbox: Checkbox, trailing: Option<String>, cx: &App) -> AnyElement {
    let muted = UiColors::of(cx).muted;
    h_flex()
        .w_full()
        .px_3p5()
        .py_2()
        .gap_3()
        .items_center()
        .justify_between()
        .child(div().flex_1().min_w_0().child(checkbox))
        .when_some(trailing, |r, sz| {
            r.child(div().flex_shrink_0().text_xs().text_color(muted).child(sz))
        })
        .into_any_element()
}

fn toggle_set(set: &mut BTreeSet<String>, key: &str, on: bool) {
    if on {
        set.insert(key.to_string());
    } else {
        set.remove(key);
    }
}

fn render_disk_bar(
    space: Option<DiskSpace>,
    loading: bool,
    disk_bytes: u64,
    verdict: DiskVerdict,
    c: UiColors,
) -> AnyElement {
    match space {
        Some(s) => {
            let (used, install) = disk_bar_fractions(s, disk_bytes);
            let install_color = match verdict {
                DiskVerdict::TooSmall { .. } | DiskVerdict::NotWritable => c.danger,
                _ => c.primary,
            };
            h_flex()
                .id("disk-bar")
                .w_full()
                .h(px(7.))
                .rounded_full()
                .overflow_hidden()
                .bg(c.muted_bg)
                .child(div().h_full().w(relative(used)).bg(c.muted.opacity(0.45)))
                .child(
                    div()
                        .h_full()
                        .w(relative(install))
                        .when(disk_bytes > 0 && s.free > 0, |el| el.min_w(px(3.)))
                        .bg(install_color),
                )
                .into_any_element()
        }
        None if loading => Placeholder::default()
            .w_full()
            .h(px(7.))
            .rounded_full()
            .into_any_element(),
        None => div()
            .w_full()
            .h(px(7.))
            .rounded_full()
            .bg(c.muted_bg)
            .into_any_element(),
    }
}

impl InstallSheet {
    pub(super) fn card(cx: &App) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        v_flex()
            .w_full()
            .rounded(cx.theme().radius_lg)
            .bg(c.secondary.opacity(0.45))
            .border_1()
            .border_color(c.border)
            .overflow_hidden()
    }

    pub(super) fn field_label(label: SharedString, cx: &App) -> AnyElement {
        div()
            .text_xs()
            .font_medium()
            .text_color(UiColors::of(cx).muted)
            .child(label)
            .into_any_element()
    }

    pub(super) fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Load::Failed(e) = &self.info {
            let login = self.info_auth_required.then(|| {
                cap_btn("install-info-aurelia-login", t("game.aurelia.login_button"))
                    .primary()
                    .icon(IconName::LogIn)
                    .on_click(|_, w, cx| irori_ui::hooks::open_aurelia_login(w, cx))
            });
            let retry = cap_btn("retry-install-info", t("game.common.retry"))
                .outline()
                .icon(IconName::RefreshCw)
                .on_click(cx.listener(|this, _, w, cx| this.fetch_info(w, cx)));
            out.push(
                v_flex()
                    .gap_2()
                    .child(Alert::error(
                        "install-info-error",
                        t_args("game.install.info_failed", &[("error", e.as_ref())]),
                    ))
                    .child(h_flex().items_center().gap_2().children(login).child(retry))
                    .into_any_element(),
            );
        }
        if self.not_installable() {
            out.push(
                Alert::warning(
                    "not-installable",
                    t(nothing_to_install_text(self.game.runner())),
                )
                .into_any_element(),
            );
        }
        if let Some(app) = self.third_party() {
            let alert = if is_unsupported_third_party(&self.game) {
                Alert::error(
                    "third-party",
                    t_args("game.install.third_party_unsupported", &[("app", &app)]),
                )
            } else {
                Alert::info(
                    "third-party",
                    t_args("game.install.third_party", &[("app", &app)]),
                )
            };
            out.push(alert.into_any_element());
        }
        let gate = self.anticheat_gate(cx);
        if let Some(report) = self.compat.as_ref().and_then(|c| c.anticheat.as_ref()) {
            if gate != InstallGate::Allowed {
                let mut col = v_flex().gap_2().child(Alert::warning(
                    "anticheat",
                    anticheat_warning(report.status, &report.anticheats),
                ));
                if gate == InstallGate::Confirm {
                    col = col.child(
                        Checkbox::new("anticheat-ack")
                            .label(t("game.install.install_anyway"))
                            .checked(self.anticheat_ack)
                            .on_change(cx.listener(|this, v: &bool, _, cx| {
                                this.anticheat_ack = *v;
                                cx.notify();
                            })),
                    );
                } else {
                    col = col
                        .child(
                            div()
                                .text_sm()
                                .text_color(UiColors::of(cx).muted)
                                .child(t("game.install.anticheat_disabled")),
                        )
                        .child(
                            cap_btn("open-advanced", t("game.install.open_settings"))
                                .outline()
                                .on_click(cx.listener(|_, _, w, cx| {
                                    super::preferences::visit(
                                        cx.entity(),
                                        "field:allowInstallationBrokenAnticheat",
                                        w,
                                        cx,
                                    );
                                })),
                        );
                }
                out.push(col.into_any_element());
            } else if let Some(note) = report.online_only_note() {
                out.push(Alert::info("anticheat-online-only", note).into_any_element());
            }
        }
        out
    }

    fn render_target_chips(
        &self,
        dir: &Path,
        c: UiColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.install_targets.len() <= 1 {
            return None;
        }
        let primary_text = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
        let (active_bg, idle_bg) = (c.primary.opacity(0.14), c.bg.opacity(0.55));
        let specs: Vec<_> = {
            let settings = irori_ui::models(cx).settings.read(cx);
            self.install_targets
                .iter()
                .enumerate()
                .map(|(ix, target)| {
                    let resolved = irori_core::paths::expand_home(
                        &settings
                            .app
                            .install_folder_in(&target.base_path, &self.id.runner),
                    );
                    let free = target
                        .free
                        .map(|f| t_args("game.disk.chip_free", &[("free", &format_bytes(f))]));
                    (ix, target.label.clone(), free, same_dir(&resolved, dir))
                })
                .collect()
        };
        Some(
            h_flex()
                .items_center()
                .gap_1p5()
                .flex_wrap()
                .children(specs.into_iter().map(|(ix, name, free_text, active)| {
                    h_flex()
                        .id(("library-folder-chip", ix))
                        .debug_selector(move || format!("library-folder-chip-{ix}"))
                        .role(Role::Button)
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .border_1()
                        .text_xs()
                        .when(active, |el| {
                            el.bg(active_bg)
                                .border_color(c.primary.opacity(0.65))
                                .text_color(c.fg)
                                .font_semibold()
                        })
                        .when(!active, |el| {
                            el.bg(idle_bg)
                                .border_color(c.border)
                                .text_color(c.muted)
                                .hover(move |s| s.bg(c.secondary).text_color(c.fg))
                        })
                        .child(Icon::new(IconName::HardDrive).xsmall())
                        .child(name)
                        .when_some(free_text, |el, free| {
                            el.child(
                                div()
                                    .text_color(if active { primary_text } else { c.muted })
                                    .child(free),
                            )
                        })
                        .on_action(cx.listener(move |this, _: &Confirm, w, cx| {
                            this.select_install_target(ix, w, cx);
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.select_install_target(ix, w, cx);
                        }))
                }))
                .into_any_element(),
        )
    }

    pub(super) fn render_location(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.is_modify() {
            return None;
        }
        let (size, space, dir) = (
            self.size(),
            self.disk.ready().copied(),
            self.install_dir(cx),
        );
        let (verdict, label) = (DiskVerdict::evaluate(space, size.disk), drive_label(&dir));
        let c = UiColors::of(cx);
        let chips = self.render_target_chips(&dir, c, cx);
        let bar = render_disk_bar(space, self.disk.is_loading(), size.disk, verdict, c);
        let (strip_summary, strip_color, error_line): (String, Hsla, Option<String>) =
            match &self.disk {
                Load::Failed(e) => (String::new(), c.danger_fg, Some(e.to_string())),
                _ => match verdict {
                    DiskVerdict::Fits { .. } => {
                        (bar_summary(verdict, space, size.disk), c.success_fg, None)
                    }
                    DiskVerdict::TooSmall { missing } => (
                        format!("{} {}", t("game.install.short_by"), format_bytes(missing)),
                        c.danger_fg,
                        Some(bar_summary(verdict, space, size.disk)),
                    ),
                    DiskVerdict::NotWritable => (
                        String::new(),
                        c.danger_fg,
                        Some(bar_summary(verdict, space, size.disk)),
                    ),
                    DiskVerdict::Unknown => (bar_summary(verdict, space, size.disk), c.muted, None),
                },
            };

        let path_row = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                capsule_input_shell(cx)
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .py_0p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.path).appearance(false)),
                    ),
            )
            .child(
                Button::new("install-destinations")
                    .outline()
                    .rounded_full()
                    .icon(IconName::Settings)
                    .tooltip(t("game.install.folders"))
                    .accessibility_label(t("game.install.folders"))
                    .on_click(cx.listener(|_, _, w, cx| {
                        super::preferences::visit(cx.entity(), "storage/folders", w, cx)
                    })),
            )
            .child(
                Button::new("browse-install-dir")
                    .outline()
                    .rounded_full()
                    .icon(IconName::FolderOpen)
                    .label(t("game.common.browse"))
                    .on_click(cx.listener(|this, _, w, cx| this.browse_folder(false, w, cx))),
            );

        let xs_med = |text: String, color: Hsla| {
            div()
                .flex_shrink_0()
                .text_xs()
                .font_medium()
                .text_color(color)
                .child(text)
        };
        let disk_strip = v_flex()
            .w_full()
            .border_t_1()
            .border_color(c.border)
            .bg(c.bg.opacity(0.45))
            .px_4()
            .py_2p5()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(IconName::HardDrive).xsmall().text_color(c.muted))
                            .when(!label.is_empty(), |row| row.child(xs_med(label, c.muted))),
                    )
                    .child(div().flex_1().min_w(rems(4.)).child(bar))
                    .when(!strip_summary.is_empty(), |row| {
                        row.child(xs_med(strip_summary, strip_color))
                    }),
            )
            .when_some(error_line, |col, msg| {
                col.child(div().text_xs().text_color(c.danger_fg).child(msg))
            });

        Some(
            Self::card(cx)
                .child(
                    v_flex()
                        .p_4()
                        .gap_3()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .flex_wrap()
                                .child(card_heading(
                                    IconName::Folder,
                                    t("game.install.location_heading"),
                                    c,
                                ))
                                .children(chips),
                        )
                        .child(path_row),
                )
                .child(disk_strip)
                .into_any_element(),
        )
    }

    pub(super) fn render_sdl(
        &self,
        info: &InstallInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if info.sdl.is_empty() || self.is_modify() {
            return None;
        }
        let selected_count = info
            .sdl
            .iter()
            .filter(|o| o.mandatory || self.sdl.contains(&o.id))
            .count();
        let rows = info
            .sdl
            .iter()
            .map(|opt| {
                let id = opt.id.clone();
                let cb = Checkbox::new(SharedString::from(format!("sdl-{}", opt.id)))
                    .label(opt.name.clone())
                    .checked(opt.mandatory || self.sdl.contains(&opt.id))
                    .disabled(opt.mandatory)
                    .on_change(cx.listener(move |this, v: &bool, _, cx| {
                        toggle_set(&mut this.sdl, &id, *v);
                        cx.notify();
                    }));
                checkbox_row(cb, None, cx)
            })
            .collect();
        Some(checkbox_list_card(
            IconName::Layers,
            t("game.install.optional_components"),
            selected_count,
            info.sdl.len(),
            None,
            rows,
            cx,
        ))
    }

    pub(super) fn render_dlcs(
        &self,
        info: &InstallInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if info.dlcs.is_empty() {
            return None;
        }
        let all: BTreeSet<String> = info.dlcs.iter().map(|d| d.app_name.clone()).collect();
        let all_selected = all.is_subset(&self.selected_dlcs);
        let selected_count = info
            .dlcs
            .iter()
            .filter(|d| self.selected_dlcs.contains(&d.app_name))
            .count();
        let rows = info
            .dlcs
            .iter()
            .map(|dlc| {
                let app = dlc.app_name.clone();
                let size = self
                    .dlc_sizes
                    .get(&dlc.app_name)
                    .map(|s| format_bytes(s.download));
                let cb = Checkbox::new(SharedString::from(format!("dlc-{}", dlc.app_name)))
                    .label(dlc.title.clone())
                    .checked(self.selected_dlcs.contains(&dlc.app_name))
                    .on_change(cx.listener(move |this, v: &bool, _, cx| {
                        toggle_set(&mut this.selected_dlcs, &app, *v);
                        cx.notify();
                    }));
                checkbox_row(cb, size, cx)
            })
            .collect();
        let select_all = Checkbox::new("dlc-all")
            .label(t("game.install.dlc_all"))
            .checked(all_selected)
            .on_change(cx.listener(move |this, v: &bool, _, cx| {
                if *v {
                    this.selected_dlcs.extend(all.iter().cloned());
                } else {
                    this.selected_dlcs.clear();
                }
                cx.notify();
            }))
            .into_any_element();
        Some(checkbox_list_card(
            IconName::Package,
            t("game.install.dlc"),
            selected_count,
            info.dlcs.len(),
            Some(select_all),
            rows,
            cx,
        ))
    }
}

/// Install warning for a gated anticheat, naming the products when known.
fn anticheat_warning(status: AnticheatStatus, products: &[String]) -> SharedString {
    let key = match (status, products.is_empty()) {
        (AnticheatStatus::Broken, false) => "game.install.anticheat.broken",
        (AnticheatStatus::Broken, true) => "game.install.anticheat.broken_unnamed",
        (AnticheatStatus::Denied, false) => "game.install.anticheat.denied",
        (AnticheatStatus::Denied, true) => "game.install.anticheat.denied_unnamed",
        (_, false) => "game.install.anticheat.unknown",
        (_, true) => "game.install.anticheat.unknown_unnamed",
    };
    t_args(key, &[("products", &products.join(", "))])
}
