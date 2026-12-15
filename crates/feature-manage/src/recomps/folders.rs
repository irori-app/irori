//! ROM folders modal opened from the Stores -> Recomp tab.
//!
//! Shows auto-detected multi-disk ROM folders for 1-click linking, the
//! read-only emulator folders (`iroriRomFolders`) that Recomps reuse
//! automatically, and the user's Recomp-only backup folders
//! (`iroriRecompSources`), which never add emulated titles to the Library.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::max_h_scroll;
use irori_ui::surface::{icon_halo, surface, surface_inset};

use crate::common::{backend_op, info_tip, notify_success};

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
    scanning: bool,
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
        let mut this = Self {
            rom_folders,
            recomp_sources,
            discovered: Vec::new(),
            scanning: false,
            _probe: None,
            _sub: sub,
        };
        this.scan_folders(false, window, cx);
        this
    }

    fn scan_folders(&mut self, notify: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = recomp_store(cx) else {
            return;
        };
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            Ok(store.discover_unlinked_rom_folders().await)
        });
        self._probe = Some(cx.spawn_in(window, async move |this, cx| {
            let found = task.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                let count = found.len();
                this.discovered = found;
                if notify && count > 0 {
                    notify_success(
                        t_args(
                            "manage.recomps.folders.detected_heading",
                            &[("count", &count.to_string())],
                        ),
                        window,
                        cx,
                    );
                }
                cx.notify();
            });
        }));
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
        let (muted, primary, danger, radius_lg) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.primary,
                theme.danger,
                theme.radius_lg,
            )
        };
        let discovered_all = self.discovered.clone();

        v_flex()
            .w_full()
            .gap_3p5()
            // Card 0: Auto-detected multi-disk ROM folders ready for 1-click linking.
            .when(!self.discovered.is_empty(), |col| {
                let count = self.discovered.len();
                col.child(
                    v_flex()
                        .w_full()
                        .p_3p5()
                        .gap_2p5()
                        .rounded(radius_lg)
                        .border_1()
                        .border_color(primary.opacity(0.32))
                        .bg(primary.opacity(0.08))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2p5()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_2()
                                        .child(icon_halo(
                                            IconName::FolderSearch,
                                            primary,
                                            rems(1.55),
                                            cx,
                                        ))
                                        .child(div().text_sm().font_semibold().truncate().child(
                                            t_args(
                                                "manage.recomps.folders.detected_heading",
                                                &[("count", &count.to_string())],
                                            ),
                                        )),
                                )
                                .when(count > 1, |row| {
                                    let all = discovered_all.clone();
                                    row.child(
                                        Button::new("recomp-link-all-detected")
                                            .primary()
                                            .xsmall()
                                            .rounded_full()
                                            .icon(IconName::Link)
                                            .label(t("manage.recomps.folders.link_all"))
                                            .on_click(move |_, window, cx| {
                                                let n = all.len();
                                                add_recomp_sources(all.clone(), cx);
                                                notify_success(
                                                    t_args(
                                                        "manage.recomps.banner.linked_ok",
                                                        &[("count", &n.to_string())],
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    )
                                }),
                        )
                        .child(max_h_scroll(
                            "recomp-discovered-folders",
                            rems(7.5),
                            v_flex().w_full().gap_1p5().children(
                                self.discovered.iter().enumerate().map(|(ix, path)| {
                                    let link_path = path.clone();
                                    surface_inset(cx).px_2p5().py_1p5().child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::Folder)
                                                    .xsmall()
                                                    .text_color(muted),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .truncate()
                                                    .child(SharedString::from(
                                                        path.display().to_string(),
                                                    )),
                                            )
                                            .child(
                                                Button::new(ElementId::Name(
                                                    format!("recomp-link-det-{ix}").into(),
                                                ))
                                                .outline()
                                                .xsmall()
                                                .rounded_full()
                                                .icon(IconName::Link)
                                                .label(t("manage.recomps.folders.link_one"))
                                                .on_click(move |_, window, cx| {
                                                    add_recomp_source(link_path.clone(), cx);
                                                    notify_success(
                                                        t_args(
                                                            "manage.recomps.banner.linked_ok",
                                                            &[("count", "1")],
                                                        ),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            ),
                                    )
                                }),
                            ),
                        )),
                )
            })
            // Card 1: Emulator folders (reused automatically).
            .child(
                surface(cx)
                    .p_3p5()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(t("manage.recomps.folders.shared_heading")),
                                    )
                                    .child(info_tip(
                                        "recomp-folders-shared-help",
                                        t("manage.recomps.folders.shared_help"),
                                        cx,
                                    )),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("recomp-manage-emu-roms")
                                        .outline()
                                        .xsmall()
                                        .rounded_full()
                                        .icon(IconName::FolderOpen)
                                        .label(t("manage.recomps.folders.manage_emulators"))
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                            crate::emulators::open_rom_sources_dialog(window, cx);
                                        }),
                                ),
                            ),
                    )
                    .child(if self.rom_folders.is_empty() {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(t("manage.recomps.folders.shared_empty"))
                            .into_any_element()
                    } else {
                        max_h_scroll(
                            "recomp-rom-folders",
                            rems(7.5),
                            v_flex()
                                .w_full()
                                .gap_1p5()
                                .children(self.rom_folders.iter().map(|folder| {
                                    surface_inset(cx).px_2p5().py_1p5().child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::Folder)
                                                    .xsmall()
                                                    .text_color(muted),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .truncate()
                                                    .child(SharedString::from(folder.clone())),
                                            ),
                                    )
                                })),
                        )
                        .into_any_element()
                    }),
            )
            // Card 2: Extra folders searched only by PC ports (`iroriRecompSources`).
            .child(
                surface(cx)
                    .p_3p5()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(t("manage.recomps.folders.extra_heading")),
                                    )
                                    .child(info_tip(
                                        "recomp-folders-extra-help",
                                        t("manage.recomps.folders.extra_help"),
                                        cx,
                                    )),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("recomp-add-source-folder")
                                        .outline()
                                        .xsmall()
                                        .rounded_full()
                                        .icon(IconName::FolderPlus)
                                        .label(t("manage.recomps.folders.add"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.pick_folder(window, cx);
                                        })),
                                ),
                            ),
                    )
                    .child(if self.recomp_sources.is_empty() {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(t("manage.recomps.folders.extra_empty"))
                            .into_any_element()
                    } else {
                        max_h_scroll(
                            "recomp-extra-sources",
                            rems(8.5),
                            v_flex().w_full().gap_1p5().children(
                                self.recomp_sources.iter().enumerate().map(|(ix, folder)| {
                                    let to_remove = folder.clone();
                                    let rm_label = t("manage.recomps.folders.remove");
                                    surface_inset(cx).px_2p5().py_1p5().child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::Folder)
                                                    .xsmall()
                                                    .text_color(muted),
                                            )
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
                                                .rounded_full()
                                                .icon(Icon::new(IconName::Trash).text_color(danger))
                                                .tooltip(rm_label.clone())
                                                .accessibility_label(rm_label)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.remove_source(to_remove.clone(), cx);
                                                })),
                                            ),
                                    )
                                }),
                            ),
                        )
                        .into_any_element()
                    }),
            )
            .child(
                DialogFooter::new()
                    .child(info_tip(
                        "recomp-folders-intro",
                        SharedString::from(format!(
                            "{}\n{}",
                            t("manage.recomps.folders.intro"),
                            t("manage.recomps.folders.one_off_note")
                        )),
                        cx,
                    ))
                    .child(
                        Button::new("recomp-folders-rescan")
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(IconName::RefreshCw)
                            .loading(self.scanning)
                            .disabled(self.scanning)
                            .label(t("manage.accounts.rescan"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.scan_folders(true, window, cx);
                            })),
                    )
                    .child(
                        Button::new("recomp-folders-done")
                            .primary()
                            .small()
                            .rounded_full()
                            .label(t("manage.recomps.folders.done"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
