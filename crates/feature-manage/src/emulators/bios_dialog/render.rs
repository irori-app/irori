//! Rendering for [`BiosDialog`]: detected BIOS cards, shared root folder row,
//! and scrollable per-console BIOS rows with drag-and-drop import.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, rems,
};
use irori_engines::bios::SystemState;
use irori_engines::systems;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, caption, legible};
use irori_ui::surface::hairline_color;

use super::{BiosDialog, eid};
use crate::common::PILL;
use crate::emulators::ui::{
    SHOWCASE_ORDER, bios_line, dialog_scroll_height, muted_xs, neutral_pill, scrollable_viewport,
    semantic_pill, themed_system_logo,
};

impl BiosDialog {
    fn render_system_row(
        &self,
        sys: &'static systems::System,
        installed: bool,
        saved_folder: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (radius, bg, secondary, muted, success, warning, primary, drop_bg) = (
            theme.radius,
            theme.background,
            theme.secondary,
            theme.muted_foreground,
            theme.success,
            theme.warning,
            theme.primary,
            theme.drop_target,
        );
        let hairline = hairline_color(cx);
        let warn_fg = legible(warning, &[secondary, bg], TEXT_CONTRAST, cx);
        let status = self.bios.get(&sys.id);
        let state = status.map(|b| b.state).unwrap_or(SystemState::Missing);
        let bios_detail = status.and_then(bios_line);
        let is_missing_required = matches!(state, SystemState::Missing | SystemState::Unrecognized);
        let has_saved = saved_folder.is_some_and(|s| !s.trim().is_empty());
        let saved_path = saved_folder
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let is_busy = self.busy.as_deref() == Some(sys.id.as_str());

        let status_tag = match state {
            SystemState::Ready => semantic_pill(t("manage.emulators.bios.ready"), success, cx),
            SystemState::Missing => {
                semantic_pill(t("manage.emulators.platform.missing_bios"), warning, cx)
            }
            SystemState::Unrecognized => {
                semantic_pill(t("manage.emulators.bios.tag_unverified"), warning, cx)
            }
            SystemState::Optional => neutral_pill(t("manage.emulators.bios.tag_optional"), cx),
        };

        let logo = themed_system_logo(&sys.id, rems(3.8), rems(1.6), &sys.short, true, cx);
        let logo_box = div()
            .w(rems(4.5))
            .h(rems(2.2))
            .px_1p5()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(hairline)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(logo);

        let folder_subtitle: Option<(bool, SharedString)> = match (saved_folder, state) {
            (Some(dir), SystemState::Ready) if !dir.trim().is_empty() => {
                Some((false, SharedString::from(dir.to_string())))
            }
            (Some(dir), _) if !dir.trim().is_empty() => {
                let extra = bios_detail
                    .as_ref()
                    .map(|(_, line)| format!("{dir} · {line}"))
                    .unwrap_or_else(|| dir.to_string());
                Some((is_missing_required, SharedString::from(extra)))
            }
            (_, SystemState::Ready) => Some((false, t("manage.emulators.bios.using_shared"))),
            _ => bios_detail,
        };

        let file_id = sys.id.clone();
        let file_name = sys.name.clone();
        let choose_id = sys.id.clone();
        let choose_name = sys.name.clone();
        let clear_id = sys.id.clone();
        let drop_id = sys.id.clone();
        let choose_label = if has_saved {
            t("manage.emulators.bios.change_folder")
        } else {
            t("manage.emulators.bios.folder_short")
        };

        let file_btn = Button::new(eid("bios-file-sys", &sys.id))
            .xsmall()
            .rounded(PILL)
            .icon(IconName::File)
            .label(t("manage.emulators.bios.add_file"))
            .loading(is_busy)
            .disabled(self.busy.is_some())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_system_files(file_id.clone(), file_name.clone(), window, cx)
            }));
        let file_btn = if installed && is_missing_required && !has_saved {
            file_btn.primary()
        } else {
            file_btn.outline()
        };

        let folder_btn = Button::new(eid("bios-choose-sys", &sys.id))
            .outline()
            .xsmall()
            .rounded(PILL)
            .icon(IconName::FolderOpen)
            .label(choose_label)
            .disabled(self.busy.is_some())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_system_folder(choose_id.clone(), choose_name.clone(), window, cx)
            }));

        h_flex()
            .id(eid("bios-row", &sys.id))
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(if installed && is_missing_required {
                warning.opacity(0.45)
            } else {
                hairline
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(primary).bg(drop_bg)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.handle_system_drop(drop_id.clone(), paths.paths(), window, cx)
            }))
            .child(logo_box)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(div().text_sm().font_semibold().child(sys.name.clone()))
                            .child(status_tag),
                    )
                    .when_some(folder_subtitle, |col, (is_warn, text)| {
                        col.child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(if is_warn { warn_fg } else { muted })
                                .child(text),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when_some(saved_path, |row, dir| {
                        row.child(
                            Button::new(eid("bios-open-sys", &sys.id))
                                .ghost()
                                .xsmall()
                                .compact()
                                .rounded(PILL)
                                .icon(IconName::ExternalLink)
                                .tooltip(t("manage.emulators.bios.open_folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                        )
                        .child(
                            Button::new(eid("bios-clear-sys", &sys.id))
                                .ghost()
                                .xsmall()
                                .compact()
                                .rounded(PILL)
                                .icon(IconName::X)
                                .tooltip(t("manage.emulators.bios.clear_folder"))
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.clear_system_folder(clear_id.clone(), window, cx)
                                })),
                        )
                    })
                    .child(file_btn)
                    .child(folder_btn),
            )
            .into_any_element()
    }
}

impl Render for BiosDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(statuses) = self.statuses.as_ref() else {
            return h_flex()
                .py_8()
                .justify_center()
                .child(Spinner::new())
                .into_any_element();
        };
        let theme = cx.theme();
        let (radius, secondary, muted, info) = (
            theme.radius,
            theme.secondary,
            theme.muted_foreground,
            theme.info,
        );
        let hairline = hairline_color(cx);
        let app = backend(cx).settings.app();
        let shared_folder = app.bios_folder.clone();
        let has_shared = !shared_folder.trim().is_empty();
        let shared_path = has_shared.then(|| PathBuf::from(&shared_folder));
        let per_system = app.system_bios_folders.clone();
        let shared_busy = self.busy.as_deref() == Some("shared");

        let detected_cards: Vec<AnyElement> = self
            .detected
            .iter()
            .enumerate()
            .map(|(ix, det)| {
                let sys_names: Vec<String> = det
                    .systems
                    .iter()
                    .take(4)
                    .map(|id| {
                        systems::get(id)
                            .map(|s| s.short.clone())
                            .unwrap_or_else(|| id.clone())
                    })
                    .collect();
                let summary = t_args(
                    "manage.emulators.bios.detected_found",
                    &[("source", &det.label), ("systems", &sys_names.join(", "))],
                );
                let det_clone = det.clone();
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded(radius)
                    .bg(info.opacity(0.10))
                    .border_1()
                    .border_color(info.opacity(0.32))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(IconName::FolderSearch).small().text_color(info))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div().text_xs().font_semibold().truncate().child(summary),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .child(det.path.display().to_string()),
                                    ),
                            ),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("bios-use-detected-{ix}").into()))
                            .primary()
                            .xsmall()
                            .rounded(PILL)
                            .label(t("manage.emulators.bios.use_detected"))
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_detected(det_clone.clone(), window, cx)
                            })),
                    )
                    .into_any_element()
            })
            .collect();

        let shared_card = h_flex()
            .w_full()
            .px_3()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(Icon::new(IconName::Cpu).small().text_color(muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(t("manage.emulators.bios.shared_title")),
                            )
                            .child(div().text_xs().text_color(muted).truncate().child(
                                if has_shared {
                                    SharedString::from(shared_folder)
                                } else {
                                    t("manage.emulators.bios.shared_hint")
                                },
                            )),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when_some(shared_path, |row, dir| {
                        row.child(
                            Button::new("bios-open-shared")
                                .ghost()
                                .xsmall()
                                .compact()
                                .rounded(PILL)
                                .icon(IconName::ExternalLink)
                                .tooltip(t("manage.emulators.bios.open_folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                        )
                        .child(
                            Button::new("bios-clear-shared")
                                .ghost()
                                .xsmall()
                                .compact()
                                .rounded(PILL)
                                .icon(IconName::X)
                                .tooltip(t("manage.emulators.bios.clear_folder"))
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_shared_folder(window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("bios-choose-shared")
                            .outline()
                            .xsmall()
                            .rounded(PILL)
                            .icon(IconName::FolderOpen)
                            .label(if has_shared {
                                t("manage.emulators.bios.change_folder")
                            } else {
                                t("manage.emulators.bios.choose")
                            })
                            .loading(shared_busy)
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_shared_folder(window, cx)
                            })),
                    ),
            );

        let showcase_rank = |id: &str| {
            SHOWCASE_ORDER
                .iter()
                .position(|s| *s == id)
                .unwrap_or(usize::MAX)
        };
        let mut installed_systems: Vec<&'static systems::System> = Vec::new();
        let mut other_systems: Vec<&'static systems::System> = Vec::new();
        for sys in systems::all() {
            if sys.bios.files.is_empty() {
                continue;
            }
            if Self::system_installed(&sys.id, statuses, cx) {
                installed_systems.push(sys);
            } else {
                other_systems.push(sys);
            }
        }
        irori_core::util::sort_by_key(&mut installed_systems, |sys| {
            let needs_bios = self.bios.get(&sys.id).is_some_and(|b| {
                matches!(b.state, SystemState::Missing | SystemState::Unrecognized)
            });
            (!needs_bios, showcase_rank(&sys.id))
        });
        irori_core::util::sort_by_key(&mut other_systems, |sys| {
            let has_own = per_system
                .get(&sys.id)
                .is_some_and(|s| !s.trim().is_empty());
            (!has_own, showcase_rank(&sys.id))
        });

        let installed_rows: Vec<AnyElement> = installed_systems
            .iter()
            .map(|sys| {
                self.render_system_row(sys, true, per_system.get(&sys.id).map(String::as_str), cx)
            })
            .collect();
        let other_rows: Vec<AnyElement> = other_systems
            .iter()
            .map(|sys| {
                self.render_system_row(sys, false, per_system.get(&sys.id).map(String::as_str), cx)
            })
            .collect();

        let systems = v_flex()
            .id("bios-systems-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .pr_3()
            .gap_3()
            .child(
                v_flex()
                    .gap_2()
                    .child(caption(t("manage.emulators.bios.section_installed"), cx))
                    .when(installed_rows.is_empty(), |col| {
                        col.child(muted_xs(t("manage.emulators.bios.none_installed"), cx))
                    })
                    .children(installed_rows),
            )
            .when(!other_rows.is_empty(), |col| {
                col.child(
                    v_flex()
                        .debug_selector(|| "bios-systems-other".into())
                        .gap_2()
                        .pt_1()
                        .child(caption(t("manage.emulators.bios.section_other"), cx))
                        .children(other_rows),
                )
            });

        let list_max_h = dialog_scroll_height(25., 18., window);
        v_flex()
            .id("bios-dialog")
            .debug_selector(|| "bios-dialog".into())
            .w_full()
            .gap_3()
            .children(detected_cards)
            .child(shared_card)
            .child(scrollable_viewport(
                "bios-systems-viewport",
                list_max_h,
                systems,
            ))
            .into_any_element()
    }
}
