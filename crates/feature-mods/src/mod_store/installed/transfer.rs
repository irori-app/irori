//! Portable profiles: preview clipboard contents before switching profiles.
use super::ModStoreSection;
use crate::common::{notify_success, notify_warning};
use gpui_kit::{ClipboardItem, Context, Window, assets::IconName};
use irori_services_mods::ModsServiceExt as _;
use irori_ui::i18n::{t, t_args};
impl ModStoreSection {
    pub(in crate::mod_store) fn export_profile_clipboard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_game_ok(
            |b, id| async move { b.export_mod_profile(&id).await },
            |_, json, w, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(json));
                notify_success(t("manage.mod_store.profile_exported"), w, cx);
            },
            window,
            cx,
        );
    }

    pub(in crate::mod_store) fn import_profile_clipboard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config_raw_dirty {
            self.guard_editor(Self::import_profile_clipboard, cx);
            return;
        }
        if self.selected_game.is_none() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            notify_warning(t("manage.mod_store.profile_import_empty"), window, cx);
            return;
        };
        let Some(game) = self.selected_game_info() else {
            return;
        };
        let Some(view) = &self.mods_view else {
            return;
        };
        let Ok((name, found, missing)) =
            irori_mods::profiles::preview_profile_json(&view.list, &text)
        else {
            notify_warning(t("manage.mod_store.profile_import_empty"), window, cx);
            return;
        };
        let section = cx.entity().downgrade();
        let spec = irori_ui::components::ConfirmModalSpec::new(
            "mods-profile-confirm",
            IconName::Layers,
            t("manage.mod_store.import_profile"),
            t_args(
                "manage.mod_store.profile_preview",
                &[
                    ("game", &game.title),
                    ("profile", &name),
                    ("found", &found.to_string()),
                    ("missing", &missing.to_string()),
                ],
            ),
            t("manage.mod_store.cancel"),
            t("manage.mod_store.profile_apply"),
        );
        irori_ui::components::open_confirm_modal(
            spec,
            std::rc::Rc::new(move |w, cx| {
                if let Err(err) = section.update(cx, |s, cx| {
                    if s.selected_game.as_ref() == Some(&game.id())
                        && !s.is_selected_running(cx)
                        && !s.config_raw_dirty
                    {
                        s.apply_import(text.clone(), w, cx);
                    }
                }) {
                    tracing::debug!(?err, "Mods closed before action");
                }
            }),
            window,
            cx,
        );
    }
    fn apply_import(&self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.spawn_game_ok(
            move |b, id| async move { b.import_mod_profile(&id, text).await },
            |this, p, w, cx| {
                notify_success(
                    t_args(
                        "manage.mod_store.profile_imported",
                        &[("name", p.name.as_str())],
                    ),
                    w,
                    cx,
                );
                this.load_installed(w, cx);
            },
            window,
            cx,
        );
    }
}
