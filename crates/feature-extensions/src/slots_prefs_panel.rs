//! Embedded [`PackSlotsPanel`] view hosting the 6-slot visual pack selector,
//! installed pack grid, local `.zip`/folder pack import, safe removal
//! confirmation, and inline `ValidationReport` + 1-click `--fix` diagnostics.

use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, ElementId, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Window,
};
use irori_packs::{InstalledPack, ValidationProfile};
use irori_services::Backend;
use irori_ui::components::SectionCard;
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::hooks::PackApplyCallbacks;
use irori_ui::i18n::{LanguageStamp, language, t, t_args};
use irori_ui::style::reduce_motion;
use irori_ui::toast::{notify_error, notify_info, notify_success, notify_warning};

use crate::diagnostics::{
    LocalPackImportOutcome, apply_pack_fixes, render_diagnostics_panel, render_pack_import_buttons,
    validate_installed_pack,
};
use crate::state::manager_state::{ManagerState, PackSlotKind, parse_pack_dev_flag_from_args};

use super::{
    PackActionFn, ResetSlotsFn, SlotChangeFn, apply_pack_slots_live, load_packs_snapshot,
    open_pack_uninstall_dialog, render_installed_packs_grid, render_packs_banners,
    render_slots_section, uninstall_pack_async, viewport_width_rems,
};

/// Surface variant controlling whether native file-picker import actions are shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PackPanelSurface {
    #[default]
    SettingsPacks,
    BigPicturePacks,
}

fn log_dropped(action: &str, err: anyhow::Error) {
    tracing::debug!(action, "pack slots panel dropped before update: {err:#}");
}

/// Embedded panel controlling 6-slot `PackSlotsPrefs`, installed packs, local
/// `.zip`/folder import, safe uninstall confirmation, and `ValidationReport`
/// + 1-click `--fix` diagnostics.
pub struct PackSlotsPanel {
    pub state: ManagerState,
    pub pack_apply: PackApplyCallbacks,
    surface: PackPanelSurface,
    backend: Backend,
    pub(super) scenes: crate::scene_controls::Offers,
    focus_handle: FocusHandle,
    fixing: bool,
    load_generation: u64,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl PackSlotsPanel {
    pub fn new(
        pack_apply: PackApplyCallbacks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_surface(pack_apply, PackPanelSurface::SettingsPacks, window, cx)
    }

    pub fn with_surface(
        pack_apply: PackApplyCallbacks,
        surface: PackPanelSurface,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = irori_ui::backend(cx);
        let app = backend.settings.app();
        let pack_dev_dir = parse_pack_dev_flag_from_args(std::env::args().skip(1));
        let mut state = ManagerState {
            safe_mode: backend.boot_guard.is_suppressed() || backend.ext_host.is_suppressed(),
            pack_dev_dir,
            ..Default::default()
        };
        state.sync_saved_slots(app.ui.pack_slots.clone());

        let settings = irori_ui::models(cx).settings.clone();
        let signal = crate::view::refresh_signal(cx);
        let _subscriptions = vec![
            cx.observe_in(&signal, window, |this, _, w, cx| this.refresh_packs(w, cx)),
            cx.observe(&settings, |this, settings, cx| {
                let app = &settings.read(cx).app;
                if this.state.sync_from_settings(&app.ui.pack_slots) {
                    cx.notify();
                }
            }),
        ];

        let mut panel = Self {
            state,
            pack_apply,
            surface,
            backend,
            focus_handle: cx.focus_handle(),
            fixing: false,
            load_generation: 0,
            scenes: Default::default(),
            language: LanguageStamp::new(),
            _subscriptions,
        };
        panel.refresh_packs(window, cx);
        panel
    }

    /// Surface currently hosted by this panel.
    pub fn surface(&self) -> PackPanelSurface {
        self.surface
    }

    /// Reload installed packs and their discovered asset flags off the UI thread.
    pub fn refresh_packs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        let task = load_packs_snapshot(cx);
        cx.spawn_in(window, async move |this, cx| {
            let snap = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                if this.load_generation != generation {
                    return;
                }
                if let Some(s) = snap {
                    this.scenes = s.scenes;
                    this.state.installed_packs = s.packs;
                    this.state.pack_assets = s.assets;
                    this.state.preview_mode = s.preview_mode;
                    cx.notify();
                }
            }) {
                log_dropped("refresh_packs", err);
            }
        })
        .detach();
    }

    /// Apply a single slot edit or reset all slots to default, persisting to
    /// `UiPrefs::pack_slots` and running live theme + asset side effects.
    pub fn apply_slots(
        &mut self,
        reset: bool,
        slot_edit: Option<(PackSlotKind, Option<String>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if reset {
            self.state.reset_all_slots();
        } else if let Some((slot, pack_id)) = slot_edit {
            self.state.set_slot(slot, pack_id);
        }
        self.state.mark_slots_saved();
        apply_pack_slots_live(
            &self.backend,
            self.pack_apply.clone(),
            self.state.slots.clone(),
            window,
            cx,
        );
        if reset {
            notify_info(t("settings.addons.packs.reset_done"), window, cx);
        }
        cx.notify();
    }

    fn pick_and_import(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = if directories {
            t("settings.addons.packs.import_folder_prompt")
        } else {
            t("settings.addons.local.import_zip_prompt")
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: false,
            prompt: Some(prompt),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            if let Err(err) = this.update_in(cx, |_, w, cx| {
                let weak = cx.entity().downgrade();
                crate::local_import::start(
                    path,
                    None,
                    Rc::new(move |res, w, cx| {
                        if let Err(err) =
                            weak.update(cx, |this, cx| this.handle_pack_import(res, w, cx))
                        {
                            log_dropped("import_pack", err);
                        }
                    }),
                    w,
                    cx,
                );
            }) {
                log_dropped("inspect_pack", err);
            }
        })
        .detach();
    }

    fn handle_pack_import(
        &mut self,
        res: Result<LocalPackImportOutcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match res {
            Ok(LocalPackImportOutcome::Installed(pack)) => {
                let name = pack.manifest.localized_name(&language()).to_string();
                notify_success(
                    t_args("settings.addons.packs.imported", &[("name", &name)]),
                    window,
                    cx,
                );
                self.state.clear_active_diagnostics();
                crate::view::notify_inventory_changed(cx);
            }
            Ok(LocalPackImportOutcome::NeedsFixes {
                pack_id,
                pack_name,
                pack_dir,
                can_apply_fixes,
                report,
            }) => {
                notify_warning(
                    t_args(
                        "settings.addons.packs.import_has_errors",
                        &[("name", &pack_name)],
                    ),
                    window,
                    cx,
                );
                self.state.set_active_diagnostics(
                    pack_id,
                    pack_name,
                    pack_dir,
                    can_apply_fixes,
                    report,
                );
                cx.notify();
            }
            Err(err) => notify_error(t("settings.addons.packs.import_failed"), &err, window, cx),
        }
    }

    fn validate_pack(&mut self, pack: InstalledPack, window: &mut Window, cx: &mut Context<Self>) {
        let (id, name, dir) = (
            pack.manifest.id.clone(),
            pack.manifest.localized_name(&language()).to_string(),
            pack.dir,
        );
        let task = validate_installed_pack(dir.clone(), ValidationProfile::HubStrict, cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(report) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.state
                        .set_active_diagnostics(id, name, dir, true, report);
                    cx.notify();
                })
            {
                log_dropped("validate_pack", err);
            }
        })
        .detach();
    }

    fn apply_active_fixes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self
            .state
            .active_diagnostics
            .clone()
            .filter(|a| a.can_apply_fixes && !self.fixing)
        else {
            return;
        };
        self.fixing = true;
        cx.notify();
        let task = apply_pack_fixes(
            active.pack_dir.clone(),
            active.report.diagnostics.clone(),
            active.report.profile,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                this.fixing = false;
                match res {
                    Ok(out) => {
                        let count = out.fixed_count.to_string();
                        let msg = if out.fixed_count == 1 {
                            t("settings.addons.diagnostics.fixed_one")
                        } else {
                            t_args(
                                "settings.addons.diagnostics.fixed_other",
                                &[("count", &count)],
                            )
                        };
                        notify_success(msg, w, cx);
                        let fixed_id = active.pack_id.clone();
                        this.state.set_active_diagnostics(
                            active.pack_id,
                            active.pack_name,
                            active.pack_dir,
                            true,
                            out.updated_report,
                        );
                        this.refresh_packs(w, cx);
                        if this.state.is_pack_active(&fixed_id) {
                            this.apply_slots(false, None, w, cx);
                        }
                    }
                    Err(err) => {
                        notify_error(t("settings.addons.diagnostics.fix_failed"), &err, w, cx)
                    }
                }
                cx.notify();
            }) {
                log_dropped("apply_active_fixes", err);
            }
        })
        .detach();
    }

    fn confirm_remove_pack(
        &mut self,
        pack: InstalledPack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (pack_id, pack_name) = (
            pack.manifest.id.clone(),
            pack.manifest.localized_name(&language()).to_string(),
        );
        self.state
            .request_uninstall_pack(pack_id.clone(), pack_name.clone());
        let entity = cx.entity().clone();
        open_pack_uninstall_dialog(
            pack_id,
            pack_name,
            Rc::new(move |id, name, w, cx| {
                entity.update(cx, |this, cx| {
                    this.state.cancel_uninstall();
                    let task = uninstall_pack_async(id.clone(), this.state.slots.clone(), cx);
                    cx.spawn_in(w, async move |this, cx| {
                        let res = task.await;
                        if let Err(err) = this.update_in(cx, |this, w, cx| match res {
                            Ok(updated) => {
                                let changed = updated != this.state.slots;
                                this.scenes.remove(&id);
                                this.state.remove_pack_from_state(&id);
                                crate::view::notify_inventory_changed(cx);
                                if changed {
                                    this.state.sync_saved_slots(updated);
                                    this.apply_slots(false, None, w, cx);
                                }
                                notify_success(
                                    t_args("settings.addons.packs.removed", &[("name", &name)]),
                                    w,
                                    cx,
                                );
                                cx.notify();
                            }
                            Err(err) => {
                                notify_error(t("settings.addons.packs.remove_failed"), &err, w, cx)
                            }
                        }) {
                            log_dropped("remove_pack", err);
                        }
                    })
                    .detach();
                });
            }),
            window,
            cx,
        );
    }

    fn render_import_buttons(&self, cx: &Context<Self>) -> AnyElement {
        let (e_zip, e_dir) = (cx.entity().clone(), cx.entity().clone());
        render_pack_import_buttons(
            Rc::new(move |w, cx| e_zip.update(cx, |this, cx| this.pick_and_import(false, w, cx))),
            Rc::new(move |w, cx| e_dir.update(cx, |this, cx| this.pick_and_import(true, w, cx))),
        )
    }

    fn render_diagnostics(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let active = self.state.active_diagnostics.as_ref()?;
        let on_fix = active.can_apply_fixes.then(|| {
            let e_fix = cx.entity().clone();
            Rc::new(move |w: &mut Window, cx: &mut App| {
                e_fix.update(cx, |this, cx| this.apply_active_fixes(w, cx));
            }) as crate::diagnostics::DiagnosticsActionFn
        });
        let e_close = cx.entity().clone();
        Some(render_diagnostics_panel(
            SharedString::from(active.pack_name.clone()),
            &active.report,
            self.fixing,
            on_fix,
            Some(Rc::new(move |_, cx| {
                e_close.update(cx, |this, cx| {
                    this.state.clear_active_diagnostics();
                    cx.notify();
                });
            })),
            cx,
        ))
    }

    fn render_packs_content(&self, viewport_rem: f32, cx: &Context<Self>) -> AnyElement {
        let e = cx.entity().clone();
        let (e1, e2, e3, e4) = (e.clone(), e.clone(), e.clone(), e);
        let on_slot: SlotChangeFn = Rc::new(move |s, p, w, cx| {
            e1.update(cx, |t, cx| t.apply_slots(false, Some((s, p)), w, cx))
        });
        let on_reset: ResetSlotsFn =
            Rc::new(move |w, cx| e2.update(cx, |t, cx| t.apply_slots(true, None, w, cx)));
        let on_val: PackActionFn =
            Rc::new(move |p, w, cx| e3.update(cx, |t, cx| t.validate_pack(p, w, cx)));
        let on_rm: PackActionFn =
            Rc::new(move |p, w, cx| e4.update(cx, |t, cx| t.confirm_remove_pack(p, w, cx)));
        let trailing = (self.surface == PackPanelSurface::SettingsPacks)
            .then(|| self.render_import_buttons(cx));
        let pack_refs: Vec<&InstalledPack> = self.state.installed_packs.iter().collect();
        let grid = render_installed_packs_grid(&pack_refs, viewport_rem, on_val, on_rm, cx);
        let slots = render_slots_section(
            &self.state,
            viewport_rem,
            self.state.safe_mode,
            on_slot,
            on_reset,
            cx,
        );
        v_flex()
            .w_full()
            .gap_3()
            .when(self.surface == PackPanelSurface::SettingsPacks, |d| {
                d.child(h_flex().child(crate::help::button(crate::help::Topic::Install)))
            })
            .child(slots)
            .when(self.surface == PackPanelSurface::SettingsPacks, |col| {
                col.children(super::layout::controls(&self.backend, &self.scenes, cx))
                    .child(super::profiles::button(
                        cx,
                        self.state.safe_mode || self.state.pack_dev_dir.is_some(),
                    ))
                    .children(
                        irori_ui::hooks::studio::hooks(cx)
                            .and_then(|h| h.appearance_buttons)
                            .map(|f| f(cx)),
                    )
            })
            .child(
                SectionCard::new()
                    .id(ElementId::Name(SharedString::new_static(
                        "addons-installed-packs-card",
                    )))
                    .debug_selector(SharedString::new_static("addons-installed-packs-card"))
                    .title(t("settings.addons.packs.title"))
                    .padded(true)
                    .opt_header_trailing(trailing)
                    .row(grid),
            )
            .into_any_element()
    }
}

impl Render for PackSlotsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.notify();
        }
        let _reduced = reduce_motion(cx);
        if self.surface == PackPanelSurface::SettingsPacks {
            register_zone(ZoneSlot::Content, &self.focus_handle, window, cx);
        }
        let viewport_rem = match self.surface {
            PackPanelSurface::SettingsPacks => viewport_width_rems(window),
            PackPanelSurface::BigPicturePacks => viewport_width_rems(window).min(40.0),
        };
        v_flex()
            .id("pack-slots-panel")
            .debug_selector(|| "pack-slots-panel".into())
            .track_focus(&self.focus_handle)
            .w_full()
            .gap_3()
            .children(render_packs_banners(&self.state, cx))
            .when_some(self.render_diagnostics(cx), |col, diag| col.child(diag))
            .child(self.render_packs_content(viewport_rem, cx))
    }
}

/// Build the `Settings > Appearance` 6-slot Packs & Diagnostics panel view.
pub fn packs_settings_panel_view(
    pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| PackSlotsPanel::new(pack_apply, window, cx))
        .into()
}

/// Build the Big Picture Packs panel view embedded in Big Picture settings.
pub fn bp_packs_panel_view(
    pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| {
        PackSlotsPanel::with_surface(pack_apply, PackPanelSurface::BigPicturePacks, window, cx)
    })
    .into()
}
