//! Open only after reading and validating the profile on a backend worker.
//! All steps, including a color drag, remain local until explicit Save.
mod controls;
pub(crate) mod wheel;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::assets::IconName as I;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_addon_options::{Control, Schema, Selection};
use irori_packs::options::ProfileOptions;
use irori_services::Backend;
use irori_ui::{
    backend,
    components::{
        CapsuleBtn, CapsuleBtnExt as _, CapsuleBtnVariant, ModalShellSpec, PillTone, modal_footer,
        open_modal_shell,
    },
    i18n::{language, t},
    toast::notify_error,
};
use serde_json::Value;
use std::{collections::BTreeMap, rc::Rc};

#[derive(Clone)]
enum Source {
    Theme(u64),
    Extension(std::sync::Arc<irori_extensions::ExtensionManifest>),
}
#[derive(Clone)]
struct Subject {
    id: String,
    title: String,
    source: Source,
    schema: Schema,
    profile: Option<ProfileOptions>,
    hints: Option<fn(&App, bool) -> AnyElement>,
}

impl Subject {
    fn save_options(&self, b: &Backend, edits: &BTreeMap<String, Option<Value>>) -> Result<()> {
        ensure!(!b.boot_guard.is_suppressed(), "addons unavailable");
        match &self.source {
            Source::Theme(revision) => {
                if let Some(profile) = &self.profile {
                    profile.save(&b.packs, b.settings.as_ref(), *revision, &self.id, edits)
                } else {
                    let ui = &b.settings.app().ui;
                    ensure!(
                        ui.theme_profiles.is_empty() && ui.pack_slots.theme_overrides.is_empty(),
                        "appearance changed"
                    );
                    b.packs.save_options(*revision, &self.id, edits)
                }
            }
            Source::Extension(manifest) => b.ext_host.save_options(manifest, edits),
        }
    }

    fn reload_options(&self, window: &mut Window, cx: &mut App) {
        if matches!(self.source, Source::Extension(_)) {
            crate::slot_host::invalidate_slots(cx);
            cx.refresh_windows();
            return;
        }
        let b = backend(cx);
        let slots = b.settings.app().ui.pack_slots.clone();
        if slots.effective_desktop_pack() == Some(self.id.as_str())
            || irori_packs::composition::PackSlotKind::PARTS
                .iter()
                .any(|s| s.explicit(&slots) == Some(&self.id))
        {
            crate::slots_prefs::apply_pack_slots_live(
                &b,
                irori_ui::hooks::pack_apply_callbacks(cx),
                slots,
                window,
                cx,
            );
        }
        cx.refresh_windows();
    }
}

pub(crate) fn pack(
    id: String,
    hints: Option<fn(&App, bool) -> AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    let rev = backend(cx).packs.inventory_revision();
    load(id, Source::Theme(rev), hints, window, cx);
}

pub(crate) fn extension(
    manifest: irori_extensions::ExtensionManifest,
    window: &mut Window,
    cx: &mut App,
) {
    load(
        manifest.id.clone(),
        Source::Extension(manifest.into()),
        None,
        window,
        cx,
    );
}

fn load(
    id: String,
    source: Source,
    hints: Option<fn(&App, bool) -> AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    let b = backend(cx);
    if b.boot_guard.is_suppressed() {
        return;
    }
    let lang = language();
    let packs = b.packs.clone();
    let settings = b.settings.clone();
    let host = b.ext_host.clone();
    let error_key = if matches!(source, Source::Theme(_)) {
        "settings.addons.packs.apply_failed"
    } else {
        "settings.common.try_again"
    };
    let task = irori_ui::run(cx, async move {
        b.spawn_blocking(move || {
            let mut profile = None;
            let (title, schema, saved) = match &source {
                Source::Theme(rev) => {
                    let inv = packs.inventory();
                    ensure!(inv.revision() == *rev, "theme changed");
                    let m = &inv.get(&id).context("theme removed")?.manifest;
                    let (scope, saved) =
                        ProfileOptions::for_theme(&settings.app().ui, m, packs.load_options(m)?)?;
                    profile = scope;
                    (
                        m.localized_name(&lang).to_owned(),
                        m.options.as_deref().context("no controls")?.clone(),
                        saved,
                    )
                }
                Source::Extension(m) => (
                    m.name.clone(),
                    m.options.as_deref().context("no controls")?.clone(),
                    host.load_options(m)?,
                ),
            };
            let subject = Subject {
                profile,
                hints,
                id,
                title,
                source,
                schema,
            };
            Ok((subject, saved))
        })
        .await?
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(e) = cx.update(|w, cx| match result {
                Ok((subject, saved)) if !w.has_active_dialog(cx) => {
                    open_options(subject, saved, w, cx);
                }
                Ok(_) => (),
                Err(err) => {
                    tracing::warn!("opening author options: {err:#}");
                    notify_error(t(error_key), &err, w, cx);
                }
            }) {
                tracing::debug!("options window closed: {e:#}");
            }
        })
        .detach();
}

struct Editor {
    subject: Subject,
    saved: Selection,
    draft: Selection,
    index: usize,
    digit: usize,
    focus: FocusHandle,
    saving: bool,
}

fn open_options(
    subject: Subject,
    saved: Selection,
    w: &mut Window,
    cx: &mut App,
) -> gpui_kit::Entity<Editor> {
    let spec = ModalShellSpec {
        title: format!("{} · {}", subject.title, t("settings.pref.customize")).into(),
        width_rems: 32.,
        icon: Some((I::SlidersHorizontal, PillTone::Primary)),
        scroll: Some(("author-controls".into(), 30.)),
        on_close: None,
    };
    let focus = cx.focus_handle();
    let view = cx.new(|_| Editor {
        subject,
        saved: saved.clone(),
        draft: saved,
        index: 0,
        digit: 0,
        focus: focus.clone(),
        saving: false,
    });
    let body = view.clone();
    let handle = view.clone();
    open_modal_shell(
        spec,
        Rc::new(move |_, _| body.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            let editor = view.read(cx);
            let saving = editor.saving;
            let disabled = saving || editor.draft == editor.saved;
            let save = view.clone();
            modal_footer(
                if editor.subject.hints.is_none() {
                    Some(
                        format!(
                            "⌫  {}    ↵  {}",
                            t("settings.addons.action.reset"),
                            t("settings.common.save")
                        )
                        .into(),
                    )
                } else {
                    None
                },
                vec![
                    CapsuleBtn::ghost("author-cancel", t("settings.addons.action.cancel"))
                        .off(saving)
                        .on_press(|_, w, cx| w.close_dialog(cx))
                        .into_any_element(),
                    CapsuleBtn::primary("author-save", t("settings.common.save"))
                        .debug("author-save")
                        .busy(saving)
                        .off(disabled)
                        .on_press(move |_, w, cx| {
                            save.update(cx, |ed, cx| ed.commit_options(w, cx))
                        })
                        .into_any_element(),
                ],
                cx,
            )
        })),
        w,
        cx,
    );
    w.defer(cx, move |w, cx| focus.focus(w, cx));
    handle
}

impl Editor {
    fn effective(&self, field: &irori_addon_options::Field) -> Value {
        if let Some(profile) = &self.subject.profile
            && !self.draft.overridden(field)
        {
            return profile.inherited.get(field);
        }
        self.draft.get(field)
    }

    fn commit_options(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.draft == self.saved {
            return;
        }
        let b = backend(cx);
        if matches!(self.subject.source, Source::Theme(_))
            && !crate::slots_prefs::can_edit_appearance(&b, cx)
        {
            notify_error(
                t("addons.mix.title"),
                &anyhow::anyhow!("{}", t("addons.mix.conflict")),
                w,
                cx,
            );
            return;
        }
        let subject = self.subject.clone();
        let edits = self.draft.changes(&self.saved, &subject.schema);
        self.focus.focus(w, cx);
        self.saving = true;
        cx.notify();
        w.refresh();
        let writer = subject.clone();
        let task = irori_ui::run(cx, async move {
            b.clone()
                .spawn_blocking(move || writer.save_options(&b, &edits))
                .await?
        });
        let editor = cx.weak_entity();
        w.spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(e) = cx.update(|w, cx| match result {
                Ok(()) => {
                    if let Some(editor) = editor.upgrade()
                        && editor.read(cx).focus.contains_focused(w, cx)
                    {
                        w.close_dialog(cx);
                    }
                    subject.reload_options(w, cx);
                }
                Err(e) => {
                    tracing::warn!("saving author options: {e:#}");
                    if let Some(editor) = editor.upgrade() {
                        editor.update(cx, |ed, cx| {
                            ed.saving = false;
                            cx.notify();
                        });
                        w.refresh();
                    }
                    notify_error(t("settings.error.save_setting"), &e, w, cx);
                }
            }) {
                tracing::debug!("options window closed: {e:#}");
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
