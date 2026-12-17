//! ROM folders modal opened from the Stores -> Recomp tab.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, modal_footer, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::max_h_scroll;
use irori_ui::surface::{icon_halo, surface, surface_inset};
use irori_ui::theme::UiColors;

use crate::common::{
    backend_op, cap_btn, cap_btn_xs, info_tip, modal_close_btn, muted_xs, notify_success,
    row_between, title_sm,
};

use super::recomp_store;

/// Open the modal that shows shared ROM folders, detected multi-disk folders,
/// and lets users manage Recomp-only backup folders.
pub(crate) fn open_recomp_folders_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let view = cx.new(|cx| RecompFoldersDialog::new(window, cx));
    let (view_body, view_footer) = (view.clone(), view);
    open_modal_shell(
        ModalShellSpec::new(t("manage.recomps.folders.title"), 46.0),
        Rc::new(move |_, _| view_body.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            let scanning = view_footer.read(cx).scanning;
            let weak = view_footer.downgrade();
            let tip = info_tip(
                "recomp-folders-intro",
                SharedString::from(format!(
                    "{}\n{}",
                    t("manage.recomps.folders.intro"),
                    t("manage.recomps.folders.one_off_note")
                )),
                cx,
            );
            let rescan = CapsuleBtn {
                loading: scanning,
                disabled: scanning,
                ..cap_btn(
                    "recomp-folders-rescan",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::RefreshCw),
                    t("manage.accounts.rescan"),
                    move |_, w, cx| {
                        let _ = weak.update(cx, |this, cx| this.scan_folders(true, w, cx));
                    },
                )
            }
            .into_any_element();
            let done = modal_close_btn(
                "recomp-folders-done",
                t("manage.recomps.folders.done"),
                true,
            );
            modal_footer(None, vec![tip, rescan, done], cx)
        })),
        window,
        cx,
    );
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
            if let Ok(Ok(Some(paths))) = prompt.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = cx.update(|_, cx| add_recomp_sources(vec![path], cx));
            }
        })
        .detach();
    }

    fn remove_source(&self, folder: String, cx: &mut App) {
        backend_op(cx, move |b| {
            b.settings
                .update_app(|s| s.recomp_sources.retain(|p| p != &folder));
        });
    }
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
        });
    });
}

fn link_and_notify(paths: Vec<PathBuf>, window: &mut Window, cx: &mut App) {
    let n = paths.len();
    add_recomp_sources(paths, cx);
    notify_success(
        t_args(
            "manage.recomps.banner.linked_ok",
            &[("count", &n.to_string())],
        ),
        window,
        cx,
    );
}

fn folder_row(path: SharedString, trailing: Option<AnyElement>, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    surface_inset(cx)
        .px_2p5()
        .py_1p5()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(Icon::new(IconName::Folder).xsmall().text_color(muted))
                .child(div().flex_1().min_w_0().text_xs().truncate().child(path))
                .children(trailing),
        )
        .into_any_element()
}

struct FolderSectionSpec {
    heading: SharedString,
    tip_id: &'static str,
    tip_text: SharedString,
    action: AnyElement,
    empty_text: SharedString,
    scroll_id: &'static str,
    max_h_rem: f32,
    rows: Vec<AnyElement>,
}

fn folder_section(spec: FolderSectionSpec, cx: &App) -> AnyElement {
    let body = if spec.rows.is_empty() {
        muted_xs(spec.empty_text, cx).truncate().into_any_element()
    } else {
        max_h_scroll(
            spec.scroll_id,
            rems(spec.max_h_rem),
            v_flex().w_full().gap_1p5().children(spec.rows),
        )
        .into_any_element()
    };
    surface(cx)
        .p_3p5()
        .gap_2p5()
        .child(
            row_between()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .child(title_sm(spec.heading))
                        .child(info_tip(spec.tip_id, spec.tip_text, cx)),
                )
                .child(div().flex_shrink_0().child(spec.action)),
        )
        .child(body)
        .into_any_element()
}

impl Render for RecompFoldersDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let discovered_all = self.discovered.clone();

        let shared_rows = self
            .rom_folders
            .iter()
            .map(|f| folder_row(SharedString::from(f.clone()), None, cx))
            .collect();
        let extra_rows = self
            .recomp_sources
            .iter()
            .enumerate()
            .map(|(ix, folder)| {
                let to_remove = folder.clone();
                let rm_label = t("manage.recomps.folders.remove");
                let rm_btn = Button::new(ElementId::Name(format!("recomp-rm-src-{ix}").into()))
                    .ghost()
                    .xsmall()
                    .compact()
                    .rounded_full()
                    .icon(Icon::new(IconName::Trash).text_color(c.danger))
                    .tooltip(rm_label.clone())
                    .accessibility_label(rm_label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.remove_source(to_remove.clone(), cx);
                    }))
                    .into_any_element();
                folder_row(SharedString::from(folder.clone()), Some(rm_btn), cx)
            })
            .collect();

        v_flex()
            .w_full()
            .gap_3p5()
            .when(!self.discovered.is_empty(), |col| {
                let count = self.discovered.len();
                let det_rows = self.discovered.iter().enumerate().map(|(ix, path)| {
                    let link_path = path.clone();
                    let link_btn = cap_btn_xs(
                        ElementId::Name(format!("recomp-link-det-{ix}").into()),
                        CapsuleBtnVariant::Outline,
                        Some(IconName::Link),
                        t("manage.recomps.folders.link_one"),
                        move |_, w, cx| link_and_notify(vec![link_path.clone()], w, cx),
                    )
                    .into_any_element();
                    folder_row(
                        SharedString::from(path.display().to_string()),
                        Some(link_btn),
                        cx,
                    )
                });
                col.child(
                    v_flex()
                        .w_full()
                        .p_3p5()
                        .gap_2p5()
                        .rounded(cx.theme().radius_lg)
                        .border_1()
                        .border_color(c.primary.opacity(0.32))
                        .bg(c.primary.opacity(0.08))
                        .child(
                            row_between()
                                .gap_2p5()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_2()
                                        .child(icon_halo(
                                            IconName::FolderSearch,
                                            c.primary,
                                            rems(1.55),
                                            cx,
                                        ))
                                        .child(title_sm(t_args(
                                            "manage.recomps.folders.detected_heading",
                                            &[("count", &count.to_string())],
                                        ))),
                                )
                                .when(count > 1, |row| {
                                    let all = discovered_all.clone();
                                    row.child(cap_btn_xs(
                                        "recomp-link-all-detected",
                                        CapsuleBtnVariant::Primary,
                                        Some(IconName::Link),
                                        t("manage.recomps.folders.link_all"),
                                        move |_, w, cx| link_and_notify(all.clone(), w, cx),
                                    ))
                                }),
                        )
                        .child(max_h_scroll(
                            "recomp-discovered-folders",
                            rems(7.5),
                            v_flex().w_full().gap_1p5().children(det_rows),
                        )),
                )
            })
            .child(folder_section(
                FolderSectionSpec {
                    heading: t("manage.recomps.folders.shared_heading"),
                    tip_id: "recomp-folders-shared-help",
                    tip_text: t("manage.recomps.folders.shared_help"),
                    action: cap_btn_xs(
                        "recomp-manage-emu-roms",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::FolderOpen),
                        t("manage.recomps.folders.manage_emulators"),
                        |_, window, cx| {
                            window.close_dialog(cx);
                            window.defer(cx, |w, cx| {
                                crate::emulators::open_rom_sources_dialog(w, cx)
                            });
                        },
                    )
                    .into_any_element(),
                    empty_text: t("manage.recomps.folders.shared_empty"),
                    scroll_id: "recomp-rom-folders",
                    max_h_rem: 7.5,
                    rows: shared_rows,
                },
                cx,
            ))
            .child(folder_section(
                FolderSectionSpec {
                    heading: t("manage.recomps.folders.extra_heading"),
                    tip_id: "recomp-folders-extra-help",
                    tip_text: t("manage.recomps.folders.extra_help"),
                    action: cap_btn_xs(
                        "recomp-add-source-folder",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::FolderPlus),
                        t("manage.recomps.folders.add"),
                        cx.listener(|this, _, w, cx| this.pick_folder(w, cx)),
                    )
                    .into_any_element(),
                    empty_text: t("manage.recomps.folders.extra_empty"),
                    scroll_id: "recomp-extra-sources",
                    max_h_rem: 8.5,
                    rows: extra_rows,
                },
                cx,
            ))
    }
}
