//! Rendering for [`BiosDialog`]: detected BIOS cards, shared root folder row,
//! and scrollable per-console BIOS rows with drag-and-drop import.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, ExternalPaths, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div, rems,
};
use irori_engines::bios::SystemState;
use irori_engines::systems;
use irori_ui::backend;
use irori_ui::i18n::t;
use irori_ui::style::caption;
use irori_ui::theme::UiColors;

use super::{BiosDialog, eid};
use crate::common::muted_xs;
use crate::emulators::ui::{
    bios_line, btn, detected_bios_label, dialog_scroll_height, icon_btn, label_xs, logo_frame,
    neutral_pill, scrollable_viewport, semantic_pill, showcase_rank, spinner_center, surface_row,
    themed_system_logo,
};

fn folder_open_clear(
    open_id: ElementId,
    clear_id: ElementId,
    dir: PathBuf,
    disabled: bool,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    h_flex()
        .gap_1p5()
        .items_center()
        .child(
            icon_btn(
                open_id,
                IconName::ExternalLink,
                t("manage.emulators.bios.open_folder"),
            )
            .on_click(move |_, _, cx| cx.reveal_path(&dir)),
        )
        .child(
            icon_btn(
                clear_id,
                IconName::X,
                t("manage.emulators.bios.clear_folder"),
            )
            .disabled(disabled)
            .on_click(on_clear),
        )
        .into_any_element()
}

fn banner_row(
    id: ElementId,
    border: gpui_kit::Hsla,
    icon: (IconName, gpui_kit::Hsla),
    title: SharedString,
    subtitle: SharedString,
    trailing: impl IntoElement,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    surface_row(id, border, cx)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(Icon::new(icon.0).small().text_color(icon.1))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(label_xs(title))
                        .child(muted_xs(subtitle, cx).truncate()),
                ),
        )
        .child(trailing)
}
impl BiosDialog {
    fn render_system_row(
        &self,
        sys: &'static systems::System,
        installed: bool,
        saved_folder: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let drop_bg = cx.theme().drop_target;
        let status = self.bios.get(&sys.id);
        let state = status.map(|b| b.state).unwrap_or(SystemState::Missing);
        let bios_detail = status.and_then(bios_line);
        let is_missing_required = matches!(state, SystemState::Missing | SystemState::Unrecognized);
        let saved_path = saved_folder
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let has_saved = saved_path.is_some();
        let is_busy = self.busy.as_deref() == Some(sys.id.as_str());
        let any_busy = self.busy.is_some();

        let status_tag = match state {
            SystemState::Ready => semantic_pill(t("manage.emulators.bios.ready"), c.success, cx),
            SystemState::Missing => {
                semantic_pill(t("manage.emulators.platform.missing_bios"), c.warning, cx)
            }
            SystemState::Unrecognized => {
                semantic_pill(t("manage.emulators.bios.tag_unverified"), c.warning, cx)
            }
            SystemState::Optional => neutral_pill(t("manage.emulators.bios.tag_optional"), cx),
        };
        let logo = themed_system_logo(&sys.id, rems(3.8), rems(1.6), &sys.short, true, cx);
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

        let (file_id, file_name, choose_id, choose_name, clear_id, drop_id) = (
            sys.id.clone(),
            sys.name.clone(),
            sys.id.clone(),
            sys.name.clone(),
            sys.id.clone(),
            sys.id.clone(),
        );
        let file_btn = btn(
            eid("bios-file-sys", &sys.id),
            t("manage.emulators.bios.add_file"),
        )
        .map(|b| {
            if installed && is_missing_required && !has_saved {
                b.primary()
            } else {
                b.outline()
            }
        })
        .icon(IconName::File)
        .loading(is_busy)
        .disabled(any_busy)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.pick_system_files(file_id.clone(), file_name.clone(), window, cx)
        }));
        let folder_btn = btn(
            eid("bios-choose-sys", &sys.id),
            if has_saved {
                t("manage.emulators.bios.change_folder")
            } else {
                t("manage.emulators.bios.folder_short")
            },
        )
        .outline()
        .icon(IconName::FolderOpen)
        .disabled(any_busy)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.pick_system_folder(choose_id.clone(), choose_name.clone(), window, cx)
        }));

        let border = if installed && is_missing_required {
            c.warning.opacity(0.45)
        } else {
            c.hairline
        };
        let primary = c.primary;
        surface_row(eid("bios-row", &sys.id), border, cx)
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(primary).bg(drop_bg)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.handle_system_drop(drop_id.clone(), paths.paths(), window, cx)
            }))
            .child(logo_frame(rems(4.5), rems(2.2), logo, cx))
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
                                .text_color(if is_warn { c.warn_fg } else { c.muted })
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
                        row.child(folder_open_clear(
                            eid("bios-open-sys", &sys.id),
                            eid("bios-clear-sys", &sys.id),
                            dir,
                            any_busy,
                            cx.listener(move |this, _, window, cx| {
                                this.clear_system_folder(clear_id.clone(), window, cx)
                            }),
                        ))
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
            return spinner_center().into_any_element();
        };
        let c = UiColors::of(cx);
        let app = backend(cx).settings.app();
        let shared_folder = app.bios_folder.clone();
        let has_shared = !shared_folder.trim().is_empty();
        let shared_path = has_shared.then(|| PathBuf::from(&shared_folder));
        let per_system = app.system_bios_folders.clone();
        let shared_busy = self.busy.as_deref() == Some("shared");
        let any_busy = self.busy.is_some();

        let detected_cards: Vec<AnyElement> = self
            .detected
            .iter()
            .enumerate()
            .map(|(ix, det)| {
                let det_clone = det.clone();
                let use_btn = btn(
                    ElementId::Name(format!("bios-use-detected-{ix}").into()),
                    t("manage.emulators.bios.use_detected"),
                )
                .primary()
                .disabled(any_busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_detected(det_clone.clone(), window, cx)
                }))
                .into_any_element();
                banner_row(
                    ElementId::Name(format!("bios-detected-{ix}").into()),
                    c.info.opacity(0.32),
                    (IconName::FolderSearch, c.info),
                    detected_bios_label(det, 4),
                    det.path.display().to_string().into(),
                    use_btn,
                    cx,
                )
                .bg(c.info.opacity(0.10))
                .into_any_element()
            })
            .collect();

        let shared_actions = h_flex()
            .flex_shrink_0()
            .gap_1p5()
            .items_center()
            .when_some(shared_path, |row, dir| {
                row.child(folder_open_clear(
                    "bios-open-shared".into(),
                    "bios-clear-shared".into(),
                    dir,
                    any_busy,
                    cx.listener(|this, _, window, cx| this.clear_shared_folder(window, cx)),
                ))
            })
            .child(
                btn(
                    "bios-choose-shared",
                    if has_shared {
                        t("manage.emulators.bios.change_folder")
                    } else {
                        t("manage.emulators.bios.choose")
                    },
                )
                .outline()
                .icon(IconName::FolderOpen)
                .loading(shared_busy)
                .disabled(any_busy)
                .on_click(cx.listener(|this, _, window, cx| this.pick_shared_folder(window, cx))),
            );
        let shared_card = banner_row(
            "bios-shared-card".into(),
            c.hairline,
            (IconName::Cpu, c.muted),
            t("manage.emulators.bios.shared_title"),
            if has_shared {
                SharedString::from(shared_folder)
            } else {
                t("manage.emulators.bios.shared_hint")
            },
            shared_actions,
            cx,
        )
        .py_2p5();

        let (mut installed_systems, mut other_systems): (Vec<_>, Vec<_>) = systems::all()
            .iter()
            .filter(|sys| !sys.bios.files.is_empty())
            .partition(|sys| Self::system_installed(&sys.id, statuses, cx));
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

        let make_rows = |list: &[&'static systems::System], inst: bool, cx: &mut Context<Self>| {
            list.iter()
                .map(|sys| {
                    self.render_system_row(
                        sys,
                        inst,
                        per_system.get(&sys.id).map(String::as_str),
                        cx,
                    )
                })
                .collect::<Vec<_>>()
        };
        let installed_rows = make_rows(&installed_systems, true, cx);
        let other_rows = make_rows(&other_systems, false, cx);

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

        v_flex()
            .id("bios-dialog")
            .debug_selector(|| "bios-dialog".into())
            .w_full()
            .gap_3()
            .children(detected_cards)
            .child(shared_card)
            .child(scrollable_viewport(
                "bios-systems-viewport",
                dialog_scroll_height(25., 18., window),
                systems,
            ))
            .into_any_element()
    }
}
