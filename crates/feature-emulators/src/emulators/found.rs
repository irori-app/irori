//! "ROMs on this computer": the usual ROM folders Irori found (EmuDeck's,
//! RetroDECK's, a `ROMs` folder, at home and on other disks), offered a
//! system at a time.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div,
};
use irori_services::{RomPlan, RomSource, RomSourceKind};
use irori_ui::backend;
#[cfg(test)]
use irori_ui::components::clamped_modal_width;
use irori_ui::components::{ModalShellSpec, PillTone, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;

use super::ui::{
    close_btn, dialog_scroll_height, label_xs, prompt_paths, scrollable_viewport, system_name,
};
use crate::common::{PILL, muted_sm, muted_xs, notify_error, notify_success};

struct Found {
    sources: Vec<RomSource>,
    plan: RomPlan,
    picked: Vec<bool>,
}

pub(crate) struct RomSourcesDialog {
    found: Option<Found>,
    adding: bool,
}

/// Look for the usual ROM folders and offer the ones that play here.
pub fn open_rom_sources_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| RomSourcesDialog::new(window, cx));
    let spec = ModalShellSpec {
        icon: Some((IconName::FolderSearch, PillTone::Info)),
        ..ModalShellSpec::new(t("manage.rom_sources.title"), 36.)
    };
    open_modal_shell(
        spec,
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// The name of who laid a ROM folder out.
pub(crate) fn source_name(kind: RomSourceKind) -> SharedString {
    match kind {
        RomSourceKind::EmuDeck => "EmuDeck".into(),
        RomSourceKind::RetroDeck => "RetroDECK".into(),
        RomSourceKind::Exo => t("manage.rom_sources.exo"),
        RomSourceKind::Folder => t("manage.rom_sources.folder"),
    }
}

impl RomSourcesDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.rom_sources().await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((sources, plan)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.found = Some(Found {
                    picked: vec![true; plan.add.len()],
                    sources,
                    plan,
                });
                cx.notify();
            });
        })
        .detach();
        Self {
            found: None,
            adding: false,
        }
    }

    #[cfg(test)]
    fn with_found(sources: Vec<RomSource>, plan: RomPlan) -> Self {
        Self {
            found: Some(Found {
                picked: vec![true; plan.add.len()],
                sources,
                plan,
            }),
            adding: false,
        }
    }

    fn picked(&self) -> Vec<PathBuf> {
        self.found
            .as_ref()
            .map(|f| {
                f.plan
                    .add
                    .iter()
                    .zip(&f.picked)
                    .filter(|(_, on)| **on)
                    .map(|((_, folder), _)| folder.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_folders(self.picked(), window, cx);
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding {
            return;
        }
        prompt_paths(
            false,
            true,
            true,
            t("manage.emulators.folders.add"),
            window,
            cx,
            |this, paths, window, cx| this.add_folders(paths, window, cx),
        );
    }

    fn add_folders(&mut self, folders: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if folders.is_empty() || self.adding {
            return;
        }
        self.adding = true;
        cx.notify();
        let (count, b) = (folders.len(), backend(cx));
        let task = irori_ui::run(cx, async move { b.add_rom_folders(folders).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.adding = false;
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        notify_success(
                            if count == 1 {
                                t("manage.rom_sources.added_one")
                            } else {
                                t_args(
                                    "manage.rom_sources.added_other",
                                    &[("count", &count.to_string())],
                                )
                            },
                            window,
                            cx,
                        );
                    }
                    Err(e) => notify_error(t("manage.rom_sources.add_failed"), &e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for RomSourcesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(found) = &self.found else {
            return v_flex()
                .py_6()
                .gap_3()
                .items_center()
                .child(Spinner::new())
                .child(muted_sm(t("manage.rom_sources.looking"), cx));
        };
        let picked = found.picked.iter().filter(|on| **on).count();
        let mut list = v_flex().gap_2p5();
        for source in &found.sources {
            let rows: Vec<_> = found
                .plan
                .add
                .iter()
                .enumerate()
                .filter(|(_, (_, folder))| folder.starts_with(&source.root))
                .map(|(ix, (system, folder))| {
                    let name = system_name(system);
                    let folder_name = folder
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Checkbox::new(SharedString::from(format!("rom-source-{ix}")))
                                .label(name)
                                .checked(found.picked.get(ix).copied().unwrap_or(false))
                                .disabled(self.adding)
                                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                    if let Some(f) = this.found.as_mut()
                                        && let Some(p) = f.picked.get_mut(ix)
                                    {
                                        *p = *on;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(muted_xs(folder_name, cx).min_w_0().truncate())
                })
                .collect();
            if rows.is_empty() {
                continue;
            }
            list = list.child(
                surface_box(cx)
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_1p5()
                    .child(label_xs(t_args(
                        "manage.rom_sources.source",
                        &[
                            ("source", &source_name(source.kind)),
                            ("folder", &source.root.display().to_string()),
                        ],
                    )))
                    .children(rows),
            );
        }
        let nothing = found.plan.add.is_empty();
        let needs_emulators = nothing && !found.plan.unplayable.is_empty();
        v_flex()
            .gap_3()
            .child(muted_xs(
                if found.sources.is_empty() {
                    t("manage.rom_sources.none")
                } else if nothing {
                    t("manage.rom_sources.nothing_new")
                } else {
                    t("manage.rom_sources.intro")
                },
                cx,
            ))
            .when(!nothing, |d| {
                d.child(scrollable_viewport(
                    "rom-sources-viewport",
                    dialog_scroll_height(20., 18., window),
                    div()
                        .id("rom-sources-list")
                        .size_full()
                        .overflow_y_scrollbar()
                        .pr_2()
                        .child(list),
                ))
            })
            .when(found.plan.already > 0, |d| {
                d.child(muted_xs(
                    if found.plan.already == 1 {
                        t("manage.rom_sources.already_one")
                    } else {
                        t_args(
                            "manage.rom_sources.already_other",
                            &[("count", &found.plan.already.to_string())],
                        )
                    },
                    cx,
                ))
            })
            .when(!found.plan.unplayable.is_empty(), |d| {
                d.child(Alert::info(
                    "rom-sources-unplayable",
                    t_args(
                        "manage.rom_sources.unplayable",
                        &[("systems", &found.plan.unplayable.join(", "))],
                    ),
                ))
            })
            .child(
                DialogFooter::new()
                    .flex_wrap()
                    .child(
                        close_btn(
                            "rom-sources-cancel",
                            if nothing {
                                t("manage.rom_sources.close")
                            } else {
                                t("manage.rom_sources.cancel")
                            },
                        )
                        .ghost(),
                    )
                    .when(nothing, |d| {
                        let setup_btn = Button::new("rom-sources-setup")
                            .debug_selector(|| "rom-sources-setup".into())
                            .rounded(PILL)
                            .map(|b| {
                                if needs_emulators {
                                    b.primary()
                                } else {
                                    b.outline()
                                }
                            })
                            .label(t("manage.rom_sources.set_up"))
                            .disabled(self.adding)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                super::open_emulation_setup(window, cx);
                            });
                        let pick_btn = Button::new("rom-sources-pick-folder")
                            .debug_selector(|| "rom-sources-pick-folder".into())
                            .rounded(PILL)
                            .map(|b| {
                                if !needs_emulators {
                                    b.primary()
                                } else {
                                    b.outline()
                                }
                            })
                            .icon(IconName::FolderPlus)
                            .label(t("manage.rom_sources.pick_folder"))
                            .loading(self.adding)
                            .disabled(self.adding)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                            );
                        if needs_emulators {
                            d.child(pick_btn).child(setup_btn)
                        } else {
                            d.child(setup_btn).child(pick_btn)
                        }
                    })
                    .when(!nothing, |d| {
                        let label = if picked == 1 {
                            t("manage.rom_sources.add_one")
                        } else {
                            t_args(
                                "manage.rom_sources.add_other",
                                &[("count", &picked.to_string())],
                            )
                        };
                        d.child(
                            Button::new("rom-sources-add")
                                .debug_selector(|| "rom-sources-add".into())
                                .primary()
                                .rounded(PILL)
                                .icon(IconName::FolderPlus)
                                .label(label)
                                .loading(self.adding)
                                .disabled(picked == 0 || self.adding)
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px, size,
    };

    use super::*;

    struct EmptyHost;

    impl Render for EmptyHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    fn open_dialog_window(
        cx: &mut TestAppContext,
        sources: Vec<RomSource>,
        plan: RomPlan,
    ) -> VisualTestContext {
        crate::ui_tests::setup(cx);
        let (handle, _) = cx.update(|cx| {
            crate::i18n::register();
            let bounds = Bounds::centered(None, size(px(900.), px(700.)), cx);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, |_, cx| cx.new(|_| EmptyHost)).expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            let dialog = cx.new(|_| RomSourcesDialog::with_found(sources, plan));
            let width = clamped_modal_width(36., window);
            irori_ui::components::open_dialog(window, cx, move |d, _, _| {
                d.title(t("manage.rom_sources.title"))
                    .width(width)
                    .child(dialog.clone())
            });
        });
        vcx.run_until_parked();
        vcx.update(|w, cx| _ = w.draw(cx));
        vcx
    }

    #[gpui_kit::test]
    fn empty_state_offers_pick_folder_and_emulation_setup(cx: &mut TestAppContext) {
        let mut vcx = open_dialog_window(cx, Vec::new(), RomPlan::default());

        assert!(
            vcx.debug_bounds("rom-sources-pick-folder").is_some(),
            "empty state renders Pick a folder action"
        );
        let setup_bounds = vcx
            .debug_bounds("rom-sources-setup")
            .expect("empty state renders Set up emulation action");
        assert!(vcx.debug_bounds("rom-sources-add").is_none());

        // Clicking Set up emulation replaces the empty Find ROMs dialog with the setup guide.
        vcx.simulate_click(setup_bounds.center(), Modifiers::none());
        vcx.run_until_parked();
        vcx.update(|w, cx| _ = w.draw(cx));
        assert!(
            vcx.debug_bounds("setup-add-folder").is_some(),
            "clicking Set up emulation opens the emulation setup dialog"
        );
    }

    #[gpui_kit::test]
    fn non_empty_state_shows_add_button_without_empty_actions(cx: &mut TestAppContext) {
        let root = PathBuf::from("/tmp/Games/ROMs");
        let ps2_dir = root.join("ps2");
        let sources = vec![RomSource {
            root,
            kind: RomSourceKind::Folder,
            systems: vec![("ps2".into(), ps2_dir.clone())],
            unknown: Vec::new(),
        }];
        let plan = RomPlan {
            add: vec![("ps2".into(), ps2_dir)],
            already: 0,
            unplayable: Vec::new(),
        };
        let mut vcx = open_dialog_window(cx, sources, plan);

        assert!(vcx.debug_bounds("rom-sources-add").is_some());
        assert!(vcx.debug_bounds("rom-sources-pick-folder").is_none());
        assert!(vcx.debug_bounds("rom-sources-setup").is_none());
    }
}
