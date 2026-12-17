//! Body section renderers for [`InstallSheet`]: notices, install location,
//! optional components, and DLCs. Collapsible advanced options live in
//! [`super::options`].

use std::collections::BTreeSet;

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::Input;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
    alert::Alert, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement, Role,
    SharedString, Styled, div, px, relative, rems,
};
use irori_core::InstallInfo;
use irori_core::util::format_bytes;
use irori_extras::anticheat::InstallGate;
use irori_ui::components::divided_stack;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::{Route, navigate};

use super::{InstallSheet, nothing_to_install_text};
use crate::hooks::AnticheatStatus;
use crate::load::Load;
use crate::sizes::{DiskVerdict, bar_summary, disk_bar_fractions, drive_label, same_dir};
use crate::state::is_unsupported_third_party;

/// Shared card layout for checkbox lists (optional SDL components and DLCs)
/// using Wave 3's non-generic [`divided_stack`].
fn checkbox_list_card(
    icon: IconName,
    title: SharedString,
    selected_count: usize,
    total_count: usize,
    header_trailing: Option<AnyElement>,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let border = theme.border;
    let muted = theme.muted_foreground;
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
                .border_color(border)
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(icon).small().text_color(muted))
                        .child(div().text_sm().font_semibold().child(title))
                        .child(
                            Tag::secondary()
                                .xsmall()
                                .outline()
                                .child(format!("{selected_count} / {total_count}")),
                        ),
                )
                .when_some(header_trailing, |row, trailing| row.child(trailing)),
        )
        .child(divided_stack(rows, cx))
        .into_any_element()
}

impl InstallSheet {
    pub(super) fn card(cx: &App) -> gpui_kit::Div {
        let theme = cx.theme();
        v_flex()
            .w_full()
            .rounded(theme.radius_lg)
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
    }

    pub(super) fn field_label(label: SharedString, cx: &App) -> AnyElement {
        div()
            .text_xs()
            .font_medium()
            .text_color(cx.theme().muted_foreground)
            .child(label)
            .into_any_element()
    }

    pub(super) fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Load::Failed(e) = &self.info {
            out.push(
                v_flex()
                    .gap_2()
                    .child(Alert::error(
                        "install-info-error",
                        t_args("game.install.info_failed", &[("error", e.as_ref())]),
                    ))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .when(self.info_auth_required, |row| {
                                row.child(
                                    Button::new("install-info-aurelia-login")
                                        .small()
                                        .primary()
                                        .rounded_full()
                                        .icon(IconName::LogIn)
                                        .label(t("game.aurelia.login_button"))
                                        .on_click(|_, window, cx| {
                                            irori_ui::hooks::open_aurelia_login(window, cx);
                                        }),
                                )
                            })
                            .child(
                                Button::new("retry-install-info")
                                    .small()
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::RefreshCw)
                                    .label(t("game.common.retry"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.fetch_info(window, cx)
                                    })),
                            ),
                    )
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
            if is_unsupported_third_party(&self.game) {
                out.push(
                    Alert::error(
                        "third-party",
                        t_args("game.install.third_party_unsupported", &[("app", &app)]),
                    )
                    .into_any_element(),
                );
            } else {
                out.push(
                    Alert::info(
                        "third-party",
                        t_args("game.install.third_party", &[("app", &app)]),
                    )
                    .into_any_element(),
                );
            }
        }
        let gate = self.anticheat_gate(cx);
        if let Some(report) = self.compat.as_ref().and_then(|c| c.anticheat.as_ref())
            && gate != InstallGate::Allowed
        {
            let allowed = gate == InstallGate::Confirm;
            let mut col = v_flex().gap_2().child(Alert::warning(
                "anticheat",
                anticheat_warning(report.status, &report.anticheats),
            ));
            if allowed {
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
                            .text_color(cx.theme().muted_foreground)
                            .child(t("game.install.anticheat_disabled")),
                    )
                    .child(
                        Button::new("open-advanced")
                            .small()
                            .outline()
                            .rounded_full()
                            .label(t("game.install.open_settings"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                navigate(Route::Settings("advanced/compat".into()), cx);
                            }),
                    );
            }
            out.push(col.into_any_element());
        } else if let Some(note) = self
            .compat
            .as_ref()
            .and_then(|c| c.anticheat.as_ref())
            .and_then(|r| r.online_only_note())
        {
            out.push(Alert::info("anticheat-online-only", note).into_any_element());
        }
        out
    }

    pub(super) fn render_location(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.is_modify() {
            return None;
        }
        let size = self.size();
        let space = self.disk.ready().copied();
        let verdict = DiskVerdict::evaluate(space, size.disk);
        let dir = self.install_dir(cx);
        let label = drive_label(&dir);

        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let primary = theme.primary;
        let primary_text = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let danger = theme.danger;
        let success = legible(theme.success, &[theme.background], TEXT_CONTRAST, cx);
        let danger_text = legible(theme.danger, &[theme.background], TEXT_CONTRAST, cx);
        let chip_active_bg = primary.opacity(0.14);
        let chip_idle_bg = theme.background.opacity(0.55);
        let chip_hover_bg = theme.secondary;

        // Borrow `AppSettings` rather than cloning the whole struct on every render.
        let chip_specs: Vec<(usize, SharedString, Option<SharedString>, bool)> =
            if self.install_targets.len() > 1 {
                let settings = irori_ui::models(cx).settings.read(cx);
                let app = &settings.app;
                self.install_targets
                    .iter()
                    .enumerate()
                    .map(|(ix, target)| {
                        let resolved = irori_core::paths::expand_home(
                            &app.install_folder_in(&target.base_path, self.id.runner),
                        );
                        let active = same_dir(&resolved, &dir);
                        let free_text = target.free.map(|free| {
                            t_args("game.disk.chip_free", &[("free", &format_bytes(free))])
                        });
                        (ix, target.label.clone(), free_text, active)
                    })
                    .collect()
            } else {
                Vec::new()
            };

        let chips = (!chip_specs.is_empty()).then(|| {
            h_flex()
                .items_center()
                .gap_1p5()
                .flex_wrap()
                .children(chip_specs.into_iter().map(|(ix, name, free_text, active)| {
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
                            el.bg(chip_active_bg)
                                .border_color(primary.opacity(0.65))
                                .text_color(fg)
                                .font_semibold()
                        })
                        .when(!active, |el| {
                            el.bg(chip_idle_bg)
                                .border_color(border)
                                .text_color(muted)
                                .hover(move |s| s.bg(chip_hover_bg).text_color(fg))
                        })
                        .child(Icon::new(IconName::HardDrive).xsmall())
                        .child(name)
                        .when_some(free_text, |el, free| {
                            el.child(
                                div()
                                    .text_color(if active { primary_text } else { muted })
                                    .child(free),
                            )
                        })
                        .on_action(cx.listener(move |this, _: &Confirm, window, cx| {
                            this.select_install_target(ix, window, cx);
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_install_target(ix, window, cx);
                        }))
                }))
        });

        let bar: AnyElement = match space {
            Some(s) => {
                let (used, install) = disk_bar_fractions(s, size.disk);
                let install_color = match verdict {
                    DiskVerdict::TooSmall { .. } | DiskVerdict::NotWritable => danger,
                    _ => primary,
                };
                h_flex()
                    .id("disk-bar")
                    .w_full()
                    .h(px(7.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(theme.muted)
                    .child(div().h_full().w(relative(used)).bg(muted.opacity(0.45)))
                    .child(
                        div()
                            .h_full()
                            .w(relative(install))
                            .when(size.disk > 0 && s.free > 0, |el| el.min_w(px(3.)))
                            .bg(install_color),
                    )
                    .into_any_element()
            }
            None if self.disk.is_loading() => Skeleton::new()
                .w_full()
                .h(px(7.))
                .rounded_full()
                .into_any_element(),
            None => div()
                .w_full()
                .h(px(7.))
                .rounded_full()
                .bg(theme.muted)
                .into_any_element(),
        };

        let (strip_summary, strip_color, error_line): (String, Hsla, Option<String>) = match &self
            .disk
        {
            Load::Failed(e) => (String::new(), danger_text, Some(e.to_string())),
            _ => match verdict {
                DiskVerdict::Fits { .. } => (bar_summary(verdict, space, size.disk), success, None),
                DiskVerdict::TooSmall { missing } => (
                    format!("{} {}", t("game.install.short_by"), format_bytes(missing)),
                    danger_text,
                    Some(bar_summary(verdict, space, size.disk)),
                ),
                DiskVerdict::NotWritable => (
                    String::new(),
                    danger_text,
                    Some(bar_summary(verdict, space, size.disk)),
                ),
                DiskVerdict::Unknown => (bar_summary(verdict, space, size.disk), muted, None),
            },
        };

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
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            Icon::new(IconName::Folder).small().text_color(muted),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .child(t("game.install.location_heading")),
                                        ),
                                )
                                .children(chips),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .px_3()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(theme.background.opacity(0.6))
                                        .border_1()
                                        .border_color(irori_ui::surface::hairline_color(cx))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(Input::new(&self.path).appearance(false)),
                                        ),
                                )
                                .child(
                                    Button::new("browse-install-dir")
                                        .outline()
                                        .rounded_full()
                                        .icon(IconName::FolderOpen)
                                        .label(t("game.common.browse"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.browse_install_dir(window, cx)
                                        })),
                                ),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .border_t_1()
                        .border_color(border)
                        .bg(theme.background.opacity(0.45))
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
                                        .child(
                                            Icon::new(IconName::HardDrive)
                                                .xsmall()
                                                .text_color(muted),
                                        )
                                        .when(!label.is_empty(), |row| {
                                            row.child(
                                                div()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(muted)
                                                    .child(label),
                                            )
                                        }),
                                )
                                .child(div().flex_1().min_w(rems(4.)).child(bar))
                                .when(!strip_summary.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(strip_color)
                                            .child(strip_summary),
                                    )
                                }),
                        )
                        .when_some(error_line, |col, msg| {
                            col.child(div().text_xs().text_color(danger_text).child(msg))
                        }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_sdl(
        &self,
        info: &InstallInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Optional components are chosen at install time only.
        if info.sdl.is_empty() || self.is_modify() {
            return None;
        }
        let selected_count = info
            .sdl
            .iter()
            .filter(|o| o.mandatory || self.sdl.contains(&o.id))
            .count();
        let rows: Vec<AnyElement> = info
            .sdl
            .iter()
            .map(|opt| {
                let id = opt.id.clone();
                h_flex()
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .child(
                        Checkbox::new(SharedString::from(format!("sdl-{}", opt.id)))
                            .label(opt.name.clone())
                            .checked(opt.mandatory || self.sdl.contains(&opt.id))
                            .disabled(opt.mandatory)
                            .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                if *v {
                                    this.sdl.insert(id.clone());
                                } else {
                                    this.sdl.remove(&id);
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element()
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
        let muted = cx.theme().muted_foreground;
        let all: BTreeSet<String> = info.dlcs.iter().map(|d| d.app_name.clone()).collect();
        let all_selected = all.is_subset(&self.selected_dlcs);
        let selected_count = info
            .dlcs
            .iter()
            .filter(|d| self.selected_dlcs.contains(&d.app_name))
            .count();

        let rows: Vec<AnyElement> = info
            .dlcs
            .iter()
            .map(|dlc| {
                let app = dlc.app_name.clone();
                let size = self
                    .dlc_sizes
                    .get(&dlc.app_name)
                    .map(|s| format_bytes(s.download))
                    .unwrap_or_default();
                h_flex()
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        div().flex_1().min_w_0().child(
                            Checkbox::new(SharedString::from(format!("dlc-{}", dlc.app_name)))
                                .label(dlc.title.clone())
                                .checked(self.selected_dlcs.contains(&dlc.app_name))
                                .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                    if *v {
                                        this.selected_dlcs.insert(app.clone());
                                    } else {
                                        this.selected_dlcs.remove(&app);
                                    }
                                    cx.notify();
                                })),
                        ),
                    )
                    .when(!size.is_empty(), |r| {
                        r.child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(muted)
                                .child(size),
                        )
                    })
                    .into_any_element()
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
