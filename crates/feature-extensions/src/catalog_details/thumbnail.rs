//! Installed packs can include one local screenshot. Keep the color swatch
//! visible on missing assets, safe mode, package changes and during loading.
use crate::slots_prefs::{self, SeedSwatchColors};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Image, ImageFormat, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, Styled as _, StyledImage as _, Window,
    component::v_flex, div, img, rems,
};
use irori_packs::{InstalledPack, PacksService};
use std::sync::Arc;

pub(super) struct Thumbnail {
    palette: SeedSwatchColors,
    image: Option<Arc<Image>>,
    pending: bool,
    packs: PacksService,
    revision: u64,
}

impl Thumbnail {
    pub(super) fn preview(
        pack: &InstalledPack,
        packs: PacksService,
        window: &Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let id = pack.manifest.id.clone();
        let dir = pack.dir.clone();
        let win = window.window_handle();
        let palette = slots_prefs::pack_swatch_colors(pack, cx);
        let backend = irori_ui::backend(cx);
        let revision = packs.inventory_revision();
        let version = pack.manifest.version.clone();
        let declared = pack.manifest.assets.preview.is_some();
        cx.new(|cx: &mut Context<Self>| {
            cx.on_release(move |this, cx| {
                if let Some(image) = this.image.take() {
                    cx.defer(move |cx| irori_ui::art::drop_image_asset_in(image, win, cx));
                }
            })
            .detach();
            let backend_suppressed = backend.boot_guard.is_suppressed();
            if !backend_suppressed {
                let worker = packs.clone();
                let task = irori_ui::run(cx, async move {
                    backend
                        .spawn_blocking(move || {
                            let inventory = worker.inventory();
                            if inventory.revision() != revision
                                || inventory
                                    .get(&id)
                                    .is_none_or(|p| p.dir != dir || p.manifest.version != version)
                            {
                                return Ok(None);
                            }
                            Ok(inventory
                                .preview_png(&id)?
                                .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png))))
                        })
                        .await?
                });
                cx.spawn(async move |this, cx| {
                    let image = match task.await {
                        Ok(image) => image,
                        Err(error) => {
                            tracing::warn!(%error, "skipping unavailable local pack preview");
                            None
                        }
                    };
                    if let Err(error) = this.update(cx, |this, cx| {
                        if this.current(cx) && (this.pending || image.is_some()) {
                            this.pending = false;
                            this.image = image;
                            cx.notify();
                        }
                    }) {
                        tracing::debug!(%error,"closed the pack details while loading its preview");
                    }
                })
                .detach();
            }
            Self {
                palette,
                image: None,
                pending: declared && !backend_suppressed,
                packs,
                revision,
            }
        })
    }

    fn current(&self, cx: &App) -> bool {
        self.packs.inventory_revision() == self.revision
            && !irori_ui::backend(cx).boot_guard.is_suppressed()
    }
}

impl Render for Thumbnail {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut column = v_flex()
            .w_full()
            .gap_2()
            .child(slots_prefs::render_seed_swatch(self.palette, 1.15, cx));
        if let Some(image) = &self.image
            && self.current(cx)
        {
            column = column.child(
                img(image.clone())
                    .debug_selector(|| "addon-local-preview".into())
                    .w_full()
                    .h(rems(10.))
                    .object_fit(ObjectFit::Contain),
            );
        } else if self.pending && self.current(cx) {
            // Keep the footer and its click targets still during a declared image load.
            column = column.child(div().w_full().h(rems(10.)));
        }
        column
    }
}
