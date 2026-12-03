//! ROM folders modal opened from the Stores -> Recomp tab.
//!
//! Shows auto-detected multi-disk ROM folders for 1-click linking, the
//! read-only emulator folders (`iroriRomFolders`) that Recomps reuse
//! automatically, and the user's Recomp-only backup folders
//! (`iroriRecompSources`), which never add emulated titles to the Library.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use crate::common::backend_op;

use super::recomp_store;

/// Open the modal that shows shared ROM folders, detected multi-disk folders,
/// and lets users manage Recomp-only backup folders.
pub(crate) fn open_recomp_folders_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let view = cx.new(|cx| RecompFoldersDialog::new(window, cx));
    let width = window.rem_size() * 46.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t("manage.recomps.folders.title"))
            .width(width)
            .child(view.clone())
    });
}

struct RecompFoldersDialog {
    rom_folders: Vec<String>,
    recomp_sources: Vec<String>,
    discovered: Vec<PathBuf>,
    _probe: Option<Task<()>>,
    _sub: Subscription,
}

impl RecompFoldersDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let (rom_folders, recomp_sources) = {
            let app = &settings.read(cx).app;
            (app.rom_folders.clone(), app.recomp_sources.clone())
        };
        let sub = cx.observe(&settings, |this, settings, cx| {
            let app = &settings.read(cx).app;
            this.rom_folders = app.rom_folders.clone();
            this.recomp_sources = app.recomp_sources.clone();
            this.discovered.retain(|p| {
                let s = p.to_string_lossy();
                !this.rom_folders.iter().any(|r| r == s.as_ref())
                    && !this.recomp_sources.iter().any(|r| r == s.as_ref())
            });
            cx.notify();
        });
        let probe = recomp_store(cx).map(|store| {
            let task = irori_ui::run(cx, async move {
                Ok(store.discover_unlinked_rom_folders().await)
            });
            cx.spawn_in(window, async move |this, cx| {
                let found = task.await.unwrap_or_default();
                let _ = this.update(cx, |this, cx| {
                    this.discovered = found;
                    cx.notify();
                });
            })
        });
        Self {
            rom_folders,
            recomp_sources,
            discovered: Vec::new(),
            _probe: probe,
            _sub: sub,
        }
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.recomps.folders.pick_prompt")),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = cx.update(|_, cx| add_recomp_source(path, cx));
        })
        .detach();
    }

    fn remove_source(&self, folder: String, cx: &mut App) {
        backend_op(cx, move |b| {
            b.settings.update_app(|s| {
                s.recomp_sources.retain(|p| p != &folder);
            })
        });
    }
}

pub(crate) fn add_recomp_source(path: PathBuf, cx: &mut App) {
    add_recomp_sources(vec![path], cx);
}

pub(crate) fn add_recomp_sources(paths: Vec<PathBuf>, cx: &mut App) {
    let raw_paths: Vec<String> = paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .collect();
    if raw_paths.is_empty() {
        return;
    }
    backend_op(cx, move |b| {
        b.settings.update_app(|s| {
            for raw in raw_paths {
                if !s.recomp_sources.iter().any(|p| p == &raw) {
                    s.recomp_sources.push(raw);
                }
            }
        })
    });
}

impl Render for RecompFoldersDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border, card_bg, bg, primary, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.group_box,
                theme.background,
                theme.primary,
                theme.radius,
            )
        };
        let discovered_all = self.discovered.clone();

        v_flex()
            .w_full()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("manage.recomps.folders.intro")),
            )
            // Card 0: Auto-detected multi-disk ROM folders ready for 1-click linking.
            .when(!self.discovered.is_empty(), |col| {
                let count = self.discovered.len();
                col.child(
                    v_flex()
                        .w_full()
                        .p_3p5()
                        .gap_2p5()
                        .rounded(radius)
                        .border_1()
                        .border_color(primary.opacity(0.45))
                        .bg(primary.opacity(0.06))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(div().flex_1().min_w_0().text_sm().font_semibold().child(
                                    t_args(
                                        "manage.recomps.folders.detected_heading",
                                        &[("count", &count.to_string())],
                                    ),
                                ))
                                .when(count > 1, |row| {
                                    let all = discovered_all.clone();
                                    row.child(
                                        Button::new("recomp-link-all-detected")
                                            .primary()
                                            .xsmall()
                                            .label(t("manage.recomps.folders.link_all"))
                                            .on_click(move |_, _, cx| {
                                                add_recomp_sources(all.clone(), cx);
                                            }),
                                    )
                                }),
                        )
                        .child(
                            v_flex()
                                .gap_1p5()
                                .max_h(rems(7.5))
                                .overflow_y_scrollbar()
                                .children(self.discovered.iter().enumerate().map(|(ix, path)| {
                                    let link_path = path.clone();
                                    h_flex()
                                        .px_2p5()
                                        .py_1p5()
                                        .gap_2()
                                        .items_center()
                                        .rounded(radius)
                                        .border_1()
                                        .border_color(border)
                                        .bg(bg)
                                        .child(
                                            div().flex_1().min_w_0().text_xs().truncate().child(
                                                SharedString::from(path.display().to_string()),
                                            ),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(
                                                format!("recomp-link-det-{ix}").into(),
                                            ))
                                            .outline()
                                            .xsmall()
                                            .label(t("manage.recomps.folders.link_one"))
                                            .on_click(move |_, _, cx| {
                                                add_recomp_source(link_path.clone(), cx);
                                            }),
                                        )
                                })),
                        ),
                )
            })
            // Card 1: Emulator folders (reused automatically).
            .child(
                v_flex()
                    .w_full()
                    .p_3p5()
                    .gap_2p5()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("manage.recomps.folders.shared_heading")),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("recomp-manage-emu-roms")
                                        .outline()
                                        .xsmall()
                                        .icon(IconName::FolderOpen)
                                        .label(t("manage.recomps.folders.manage_emulators"))
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                            crate::emulators::open_rom_sources_dialog(window, cx);
                                        }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.recomps.folders.shared_help")),
                    )
                    .child(if self.rom_folders.is_empty() {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.recomps.folders.shared_empty"))
                            .into_any_element()
                    } else {
                        v_flex()
                            .gap_1p5()
                            .max_h(rems(7.5))
                            .overflow_y_scrollbar()
                            .children(self.rom_folders.iter().map(|folder| {
                                h_flex()
                                    .px_2p5()
                                    .py_1p5()
                                    .gap_2()
                                    .items_center()
                                    .rounded(radius)
                                    .border_1()
                                    .border_color(border)
                                    .bg(bg)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .truncate()
                                            .child(SharedString::from(folder.clone())),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
            // Card 2: Extra folders searched only by PC ports (`iroriRecompSources`).
            .child(
                v_flex()
                    .w_full()
                    .p_3p5()
                    .gap_2p5()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("manage.recomps.folders.extra_heading")),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("recomp-add-source-folder")
                                        .outline()
                                        .xsmall()
                                        .icon(IconName::FolderPlus)
                                        .label(t("manage.recomps.folders.add"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.pick_folder(window, cx);
                                        })),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.recomps.folders.extra_help")),
                    )
                    .child(if self.recomp_sources.is_empty() {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.recomps.folders.extra_empty"))
                            .into_any_element()
                    } else {
                        v_flex()
                            .gap_1p5()
                            .max_h(rems(8.5))
                            .overflow_y_scrollbar()
                            .children(self.recomp_sources.iter().enumerate().map(|(ix, folder)| {
                                let to_remove = folder.clone();
                                h_flex()
                                    .px_2p5()
                                    .py_1p5()
                                    .gap_2()
                                    .items_center()
                                    .rounded(radius)
                                    .border_1()
                                    .border_color(border)
                                    .bg(bg)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .truncate()
                                            .child(SharedString::from(folder.clone())),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("recomp-rm-src-{ix}").into(),
                                        ))
                                        .ghost()
                                        .xsmall()
                                        .compact()
                                        .icon(IconName::Trash)
                                        .accessibility_label(t("manage.recomps.folders.remove"))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.remove_source(to_remove.clone(), cx);
                                            }),
                                        ),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
            .child(Alert::info(
                "recomp-one-off-note",
                t("manage.recomps.folders.one_off_note"),
            ))
            .child(
                DialogFooter::new().child(
                    Button::new("recomp-folders-done")
                        .primary()
                        .label(t("manage.recomps.folders.done"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}
