//! Discover installed capabilities only while editing. Loading the TV home
//! screen still opens assets for the active selection alone.
use std::{cell::OnceCell, collections::BTreeMap, rc::Rc};

use gpui_kit::App;
use irori_core::settings::PackSlotsPrefs;
use irori_packs::{
    PackInventory,
    composition::{PackAssetFlags, PackSlotKind},
};

#[derive(Default)]
pub(super) struct PaneChoices {
    revision: Option<u64>,
    ready: Rc<OnceCell<Available>>,
}

#[derive(Default)]
pub(super) struct Available(BTreeMap<String, PackAssetFlags>);

pub(super) fn available(inventory: &PackInventory) -> Available {
    Available(
        inventory
            .entries()
            .iter()
            .filter_map(|p| {
                let id = &p.manifest.id;
                let flags =
                    PackAssetFlags::from_manifest_and_assets(&p.manifest, inventory.assets(id)?);
                Some((id.clone(), flags))
            })
            .collect(),
    )
}

impl Available {
    pub(super) fn ids(&self, slot: PackSlotKind) -> Vec<String> {
        std::iter::once(PackSlotsPrefs::BUILTIN.to_owned())
            .chain(
                self.0
                    .iter()
                    .filter(|(_, flags)| flags.supports_slot(slot))
                    .map(|(id, _)| id.clone()),
            )
            .collect()
    }

    pub(super) fn supports(&self, id: &str, slot: PackSlotKind) -> bool {
        self.0
            .get(id)
            .is_some_and(|flags| flags.supports_slot(slot))
    }
}

impl PaneChoices {
    pub(super) fn request(&mut self, cx: &mut App) {
        let backend = irori_ui::backend(cx);
        let rev = backend.packs.inventory_revision();
        if self.revision != Some(rev) {
            self.revision = Some(rev);
            self.ready = Rc::default();
            let weak = Rc::downgrade(&self.ready);
            let packs = backend.packs.clone();
            let task = backend.spawn_blocking(move || available(&packs.inventory()));
            cx.spawn(async move |cx| {
                let result = task.await;
                if let Some(ready) = weak.upgrade()
                    && backend.packs.inventory_revision() == rev
                {
                    match result {
                        Ok(options) => {
                            if ready.set(options).is_ok() {
                                cx.update(|cx| cx.refresh_windows());
                            }
                        }
                        Err(err) => tracing::warn!("pack choices unavailable: {err:#}"),
                    }
                }
            })
            .detach();
        }
    }

    pub(super) fn get(&self) -> Option<&Available> {
        self.ready.get()
    }
}
