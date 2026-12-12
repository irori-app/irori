//! "ROMs on this computer": the usual ROM folders Irori found (EmuDeck's,
//! RetroDECK's, a `ROMs` folder, at home and on other disks), offered a
//! system at a time. Nothing is added until the user says so; systems no
//! emulator here plays are named instead of offered.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Window, div,
};
use irori_engines::systems;
use irori_services::{RomPlan, RomSource, RomSourceKind};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::ui::{dialog_scroll_height, dialog_title, dialog_width, scrollable_viewport};
use crate::common::{PILL, notify_error, notify_success};

/// What the search found, and which of its folders are ticked.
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
    let width = dialog_width(36., window);
    window.open_dialog(cx, move |d, _, cx| {
        let title = dialog_title(
            IconName::FolderSearch,
            cx.theme().info,
            t("manage.rom_sources.title"),
            None,
            cx,
        );
        d.title(title).width(width).child(dialog.clone())
    });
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
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t("manage.emulators.folders.add")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.add_folders(paths, window, cx);
            });
        })
        .detach();
    }

    fn add_folders(&mut self, folders: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if folders.is_empty() || self.adding {
            return;
        }
        self.adding = true;
        cx.notify();
        let count = folders.len();
        let b = backend(cx);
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
        let theme = cx.theme();
        let (muted, radius, secondary) = (theme.muted_foreground, theme.radius, theme.secondary);
        let hairline = hairline_color(cx);
        let Some(found) = &self.found else {
            return v_flex()
                .py_6()
                .gap_3()
                .items_center()
                .child(Spinner::new())
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("manage.rom_sources.looking")),
                );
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
                    let name = systems::get(system).map_or(system.clone(), |s| s.name.clone());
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
                        .child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .text_color(muted)
                                .truncate()
                                .child(folder_name),
                        )
                })
                .collect();
            if rows.is_empty() {
                continue;
            }
            list = list.child(
                v_flex()
                    .p_3()
                    .gap_1p5()
                    .rounded(radius)
                    .bg(secondary)
                    .border_1()
                    .border_color(hairline)
                    .child(div().text_xs().font_semibold().truncate().child(t_args(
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
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(if found.sources.is_empty() {
                        t("manage.rom_sources.none")
                    } else if nothing {
                        t("manage.rom_sources.nothing_new")
                    } else {
                        t("manage.rom_sources.intro")
                    }),
            )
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
                d.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(if found.plan.already == 1 {
                            t("manage.rom_sources.already_one")
                        } else {
                            t_args(
                                "manage.rom_sources.already_other",
                                &[("count", &found.plan.already.to_string())],
                            )
                        }),
                )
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
                        Button::new("rom-sources-cancel")
                            .ghost()
                            .rounded(PILL)
                            .label(if nothing {
                                t("manage.rom_sources.close")
                            } else {
                                t("manage.rom_sources.cancel")
                            })
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(nothing, |d| {
                        let setup_btn = Button::new("rom-sources-setup")
                            .debug_selector(|| "rom-sources-setup".into())
                            .rounded(PILL)
                            .label(t("manage.rom_sources.set_up"))
                            .disabled(self.adding)
                            .when(needs_emulators, |b| b.primary())
                            .when(!needs_emulators, |b| b.outline())
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                super::open_emulation_setup(window, cx);
                            });
                        let pick_btn = Button::new("rom-sources-pick-folder")
                            .debug_selector(|| "rom-sources-pick-folder".into())
                            .rounded(PILL)
                            .icon(IconName::FolderPlus)
                            .label(t("manage.rom_sources.pick_folder"))
                            .loading(self.adding)
                            .disabled(self.adding)
                            .when(!needs_emulators, |b| b.primary())
                            .when(needs_emulators, |b| b.outline())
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
                        d.child(
                            Button::new("rom-sources-add")
                                .debug_selector(|| "rom-sources-add".into())
                                .primary()
                                .rounded(PILL)
                                .icon(IconName::FolderPlus)
                                .label(if picked == 1 {
                                    t("manage.rom_sources.add_one")
                                } else {
                                    t_args(
                                        "manage.rom_sources.add_other",
                                        &[("count", &picked.to_string())],
                                    )
                                })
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
            let width = dialog_width(36., window);
            window.open_dialog(cx, move |d, _, _| {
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
