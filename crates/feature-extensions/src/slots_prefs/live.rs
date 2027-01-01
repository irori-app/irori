use super::{
    App, Backend, PackApplyCallbacks, PackSlotKind, PackSlotsPrefs, Window, notify_error, t,
};
use irori_packs::composition::PackComposition;
use irori_ui::pack_theme::{load_desktop_assets, load_pack_icons};

/// Include work superseded by a newer edit. For example, if changing icons
/// while a new theme is loading, both must be published by the second callback.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SlotRequest {
    epoch: u64,
    desktop: bool,
    icons: bool,
    sound: bool,
}

impl gpui_kit::Global for SlotRequest {}

impl SlotRequest {
    pub(super) fn begin(cx: &mut App, old: &PackSlotsPrefs, new: &PackSlotsPrefs) -> Self {
        let previous = cx.try_global::<Self>().copied().unwrap_or_default();
        // An explicit refresh after an edit or removal can preserve all IDs.
        let reload = old == new;
        let next = Self {
            epoch: previous.epoch.wrapping_add(1),
            desktop: previous.desktop
                || reload
                || old.effective_desktop_pack() != new.effective_desktop_pack()
                || old.desktop_sources != new.desktop_sources
                || old.theme_overrides != new.theme_overrides,
            icons: previous.icons
                || reload
                || old.effective_icon_pack() != new.effective_icon_pack(),
            sound: previous.sound
                || reload
                || old.effective_sound_pack() != new.effective_sound_pack(),
        };
        cx.set_global(next);
        next
    }

    pub(super) fn is_current(self, cx: &App) -> bool {
        cx.try_global::<Self>() == Some(&self)
    }

    fn finish(self, cx: &mut App) {
        cx.set_global(Self {
            epoch: self.epoch,
            ..Self::default()
        });
    }
}

/// Persist the selection and load only the effective desktop and icon packs.
/// Catalog previews are temporary and own their sentinel until Keep or Discard.
pub(crate) fn apply_pack_slots_live(
    backend: &Backend,
    pack_apply: PackApplyCallbacks,
    next_slots: PackSlotsPrefs,
    window: &mut Window,
    cx: &mut App,
) {
    if backend.boot_guard.is_suppressed() {
        return;
    }
    let app = backend.settings.app();
    let request = SlotRequest::begin(cx, &app.ui.pack_slots, &next_slots);
    if app.ui.pack_slots != next_slots {
        backend
            .settings
            .update_app(|s| s.ui.pack_slots = next_slots.clone());
    }
    if !request.desktop && !request.icons {
        let trial = crate::trial_bar::current_trial_state(cx);
        request.finish(cx);
        if request.sound && !trial.is_visible() && !trial.is_busy() {
            pack_apply.invalidate_sounds();
        }
        return;
    }
    let b = backend.clone();
    let svc = b.packs.clone();
    let selected = next_slots.clone();
    let task = irori_ui::run(cx, async move {
        b.spawn_blocking(move || {
            let revision = svc.composition_revision();
            let view = PackComposition::active(&svc, &selected);
            let assets = if request.desktop && request.icons {
                load_desktop_assets(&view)
            } else if request.icons {
                let overlay = view
                    .get(PackSlotKind::Icon)
                    .filter(|p| !p.discovered.icons.is_empty())
                    .map(|p| load_pack_icons(&p.dir, &p.discovered));
                (None, overlay)
            } else {
                (
                    view.get(PackSlotKind::Desktop).map(|p| {
                        let options = view.resolved_options_for(&p);
                        let mut prepared = irori_ui::pack_theme::media::prepare(p, false);
                        prepared.options = options;
                        prepared
                    }),
                    None,
                )
            };
            (revision, assets)
        })
        .await
        .map_err(Into::into)
    });
    let b = backend.clone();
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(err) = cx.update(|window, cx| {
                if !request.is_current(cx) || b.settings.app().ui.pack_slots != next_slots {
                    return;
                }
                let state = crate::trial_bar::current_trial_state(cx);
                if state.is_visible() || state.is_busy() || b.boot_guard.is_suppressed() {
                    return;
                }
                match result {
                    Ok((rev, _)) if b.packs.composition_revision() != rev => {
                        apply_pack_slots_live(&b, pack_apply, next_slots, window, cx);
                    }
                    Ok((_, (desktop, icons))) => {
                        request.finish(cx);
                        if request.icons {
                            pack_apply.swap_icons(icons, cx);
                        }
                        if request.sound {
                            pack_apply.invalidate_sounds();
                        }
                        if request.desktop {
                            irori_ui::pack_theme::stage_prepared_pack(desktop, cx);
                            irori_ui::theme::apply(&b.settings.app().ui, Some(window), cx);
                        } else if request.icons {
                            cx.refresh_windows();
                        }
                    }
                    Err(err) => {
                        notify_error(t("settings.addons.packs.apply_failed"), &err, window, cx)
                    }
                }
            }) {
                tracing::debug!("window closed before applying pack slots: {err:#}");
            }
        })
        .detach();
}
