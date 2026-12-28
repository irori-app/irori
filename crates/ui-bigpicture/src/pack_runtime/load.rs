use super::{
    Backend, Comparison, GlyphPackCache, InstalledPackSummary, LoadedBpAssets, PackAmbientTrack,
    PackComposition, PackSlotKind, PackSlotsPrefs, PackSoundSource, PreparedPacks, PreviewStamp,
};
use std::sync::Arc;

pub async fn prepare_bp_packs(
    lang: String,
    slots: PackSlotsPrefs,
    backend: Backend,
    reusable: Option<Arc<GlyphPackCache>>,
    visuals: Option<super::VisualAssets>,
) -> anyhow::Result<PreparedPacks> {
    let service = backend.packs.clone();
    if matches!(service.preview_stamp(), PreviewStamp::Trial(..)) {
        let original = load_bp_pack_assets(
            service.clone(),
            lang.clone(),
            slots.clone(),
            backend.clone(),
            true,
            None,
            None,
        )
        .await?;
        let trial = load_bp_pack_assets(service, lang, slots, backend, false, None, None).await?;
        Ok(PreparedPacks::Trial(Box::new(Comparison {
            trial,
            original,
        })))
    } else {
        Ok(PreparedPacks::Single(Box::new(
            load_bp_pack_assets(service, lang, slots, backend, false, reusable, visuals).await?,
        )))
    }
}

/// Load installed packs, Big Picture manifest, validated `GlyphPackCache`,
/// `PackSoundSource`, and `PackAmbientTrack` completely off the GPUI UI thread.
pub(super) async fn load_bp_pack_assets(
    service: irori_packs::PacksService,
    lang: String,
    slots: PackSlotsPrefs,
    backend: Backend,
    original: bool,
    reusable: Option<Arc<GlyphPackCache>>,
    visuals: Option<super::VisualAssets>,
) -> anyhow::Result<LoadedBpAssets> {
    let (installed, bp_pack, glyph_target, sound_source, ambient_track) = backend
        .spawn_blocking(move || {
            let view = if original {
                PackComposition::saved(&service, &slots)
            } else {
                PackComposition::candidate(&service, &slots)
            };
            let installed = view
                .inventory()
                .entries()
                .iter()
                .map(|p| InstalledPackSummary {
                    id: p.manifest.id.clone(),
                    name: p.manifest.localized_name(&lang).to_owned(),
                    configurable: p.manifest.options.is_some(),
                    dir: p.dir.clone(),
                })
                .collect();
            let bp_pack = view.get(PackSlotKind::BigPicture);
            let glyph_target = view
                .get(PackSlotKind::Glyph)
                .filter(|p| !p.discovered.glyphs.is_empty())
                .map(|p| (p.manifest.id, p.dir));
            let sound = view.get(PackSlotKind::Sound);
            let sound_source = sound.as_ref().map(|p| {
                if p.is_dev && p.dir.starts_with(service.trials_root()) {
                    PackSoundSource::TrialPack {
                        trial_id: p.manifest.id.clone(),
                        pack_dir: p.dir.clone(),
                    }
                } else if p.is_dev {
                    PackSoundSource::CustomFolder(p.dir.clone())
                } else {
                    PackSoundSource::InstalledPack {
                        pack_id: p.manifest.id.clone(),
                        pack_dir: p.dir.clone(),
                    }
                }
            });
            // Ambient music inherits the screen pack only when no sound
            // slot is configured. A missing pin must never play another pack.
            let ambient_pack = if view.id(PackSlotKind::Sound).is_none()
                && !PackSlotKind::Sound.uses_builtin(&slots)
            {
                bp_pack.as_ref()
            } else {
                sound.as_ref()
            };
            let ambient = ambient_pack.and_then(|p| {
                p.discovered
                    .sounds
                    .ambient
                    .as_ref()
                    .map(|path| PackAmbientTrack {
                        pack_id: p.manifest.id.clone(),
                        path: p.dir.join(path),
                        is_trial: p.is_dev && p.dir.starts_with(service.trials_root()),
                        label: p.manifest.localized_name(&lang).to_owned().into(),
                    })
            });
            let bp_pack = bp_pack.map(|p| match visuals {
                None => irori_ui::pack_theme::media::prepare(p, true),
                Some((media, font)) => {
                    let mut cached = irori_ui::pack_theme::PreparedPack::palette(p);
                    cached.media = media;
                    cached.font = font;
                    cached
                }
            });
            (installed, bp_pack, glyph_target, sound_source, ambient)
        })
        .await
        .map_err(|e| anyhow::anyhow!("loading Big Picture pack assets failed: {e}"))?;
    let glyph_cache = if let Some((id, dir)) = glyph_target {
        if let Some(cache) = reusable.filter(|cache| cache.pack_id() == id) {
            Some(cache)
        } else {
            match GlyphPackCache::load_from_pack_dir(id, &dir).await {
                Ok(c) if !c.is_empty() => Some(Arc::new(c)),
                Ok(_) => None,
                Err(e) => {
                    tracing::warn!("ignoring invalid glyph pack: {e:#}");
                    None
                }
            }
        }
    } else {
        None
    };
    Ok(LoadedBpAssets {
        installed,
        is_trial: bp_pack.as_ref().is_some_and(|p| {
            p.is_dev && matches!(backend.packs.preview_stamp(), PreviewStamp::Trial(..))
        }),
        bp_pack,
        glyph_cache,
        sound_source,
        ambient_track,
    })
}
