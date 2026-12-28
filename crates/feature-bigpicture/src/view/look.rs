//! Big Picture view look re-exports and runtime home-row / pack sync helpers.

pub(crate) use irori_ui_bigpicture::Colors;
#[cfg(test)]
use irori_ui_bigpicture::backdrop_style::BackdropBlur;
pub(crate) use irori_ui_bigpicture::look::Look;
pub(super) use irori_ui_bigpicture::look::{InfoStyle, logo_box_size};
use irori_ui_bigpicture::pack_runtime::{
    HomeRowsInput, PackSyncAction, prepare_bp_packs, read_cached_extension_shelves, sync_home_rows,
};

impl super::BigPictureView {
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
            PackSyncAction::Compare(assets) => {
                let overrides = self.look.pack_overrides();
                self.look.pack = self.packs.apply_loaded(*assets, &overrides, cx);
                self.refresh(cx);
                cx.notify();
            }
            PackSyncAction::Load {
                generation,
                glyphs,
                wallpaper,
            } => {
                let backend = irori_ui::backend(cx);
                let lang = irori_ui::i18n::language();
                let slots = irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .ui
                    .pack_slots
                    .clone();
                let task = irori_ui::run(cx, async move {
                    prepare_bp_packs(lang, slots, backend, glyphs, wallpaper).await
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(assets) = task.await else {
                        return;
                    };
                    if let Err(e) = this.update(cx, |this, cx| {
                        let Some(assets) = this.packs.accept(generation, assets, cx) else {
                            return;
                        };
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
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
