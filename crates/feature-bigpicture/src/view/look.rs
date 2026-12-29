//! Big Picture view look re-exports and runtime home-row / pack sync helpers.

pub(crate) use irori_ui_bigpicture::Colors;
#[cfg(test)]
use irori_ui_bigpicture::backdrop_style::BackdropBlur;
pub(crate) use irori_ui_bigpicture::look::Look;
pub(super) use irori_ui_bigpicture::look::{InfoStyle, logo_box_size};
use irori_ui_bigpicture::pack_runtime::{
    HomeRowsInput, PackSyncAction, load_bp_pack_assets, read_cached_extension_shelves,
    sync_home_rows,
};

impl super::BigPictureView {
    pub(super) fn sync_presentation(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.sync_packs_runtime(window, cx);
        self.sync_extension_shelves(cx);
        if self.hearth_index.is_some() && !self.hearth_index_enabled() {
            self.hearth_index = None;
        }
        self.sync_background_grab(window, cx);
        self.sync_ambient(window, cx);
    }

    pub(super) fn refresh_home_rows(
        &mut self,
        snapshot: &irori_services::LibrarySnapshot,
        user: &irori_services::UserData,
        categories: &std::sync::Arc<irori_services::CategoryIndex>,
        max_recent: u32,
        cx: &gpui_kit::App,
    ) {
        let previous = self.grid.focused(&self.lens()).and_then(|(r, c)| {
            Some((
                self.rows.get(r)?.kind.clone(),
                self.rows.get(r)?.games.get(c)?.id(),
            ))
        });
        let input = HomeRowsInput {
            snapshot,
            user,
            categories,
            max_recent,
            native_shelves: &self.look.theme().shelves,
            pack_shelves: self.look.effective_pack_shelves(),
            raw_shelves: self.look.raw_shelves.as_deref(),
            ext_shelves: &self.packs.ext_shelves,
        };
        if sync_home_rows(&mut self.rows, &mut self.rows_key, input, cx) {
            // The letter index contains offsets into the old rows.
            self.hearth_index = None;
            let lens = self.lens();
            self.grid.clamp(&lens);
            if let Some((kind, id)) = previous
                && let Some(row) = self.rows.iter().position(|r| r.kind == kind)
                && let Some(col) = self.rows[row].games.iter().position(|g| g.id() == id)
            {
                self.grid.set(row, col, &lens);
            }
            if self.home_search.row_id.is_some() {
                self.sync_home_search(cx);
            }
        }
    }

    pub(super) fn sync_extension_shelves(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let next = read_cached_extension_shelves(cx);
        if next != self.packs.ext_shelves {
            self.packs.ext_shelves = next;
            self.refresh(cx);
        }
    }

    pub(super) fn sync_packs_runtime(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        match self.packs.prepare_sync(window, cx) {
            PackSyncAction::Unchanged => {}
            PackSyncAction::Suppressed => {
                self.packs.teardown(cx);
                self.look.pack = None;
                self.refresh(cx);
            }
            PackSyncAction::Load { generation } => {
                let backend = irori_ui::backend(cx);
                let packs_root = irori_core::Paths::get().data.join("packs");
                let lang = irori_ui::i18n::language();
                let slots = irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .ui
                    .pack_slots
                    .clone();
                let task = irori_ui::run(cx, async move {
                    load_bp_pack_assets(packs_root, lang, slots, backend).await
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(assets) = task.await else {
                        return;
                    };
                    if let Err(e) = this.update(cx, |this, cx| {
                        if this.packs.load_gen != generation {
                            return;
                        }
                        let overrides = this.look.pack_overrides();
                        this.look.pack = this.packs.apply_loaded(assets, &overrides, cx);
                        this.refresh(cx);
                        cx.notify();
                    }) {
                        tracing::debug!("BigPictureView dropped before pack assets applied: {e:#}");
                    }
                })
                .detach();
            }
        }
    }
    /// Localized `(installed_label, playtime_label)` pair for a game.
    pub(super) fn game_facts_labels(
        game: &irori_core::GameInfo,
        state: crate::model::GameState,
        cx: &gpui_kit::App,
    ) -> (gpui_kit::SharedString, gpui_kit::SharedString) {
        let library = irori_ui::models(cx).library.read(cx);
        let minutes = library.playtime_minutes(&game.id());
        let played = minutes > 0 || library.last_played(&game.id()).is_some();
        let playtime = if played {
            irori_ui::i18n::t_args(
                "bigpicture.info.played",
                &[("playtime", crate::text::playtime(minutes).as_str())],
            )
        } else {
            irori_ui::i18n::t("bigpicture.info.never_played")
        };
        let installed = irori_ui::i18n::t(if state.installed {
            "bigpicture.state.installed"
        } else {
            "bigpicture.state.not_installed"
        });
        (installed, playtime)
    }
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
