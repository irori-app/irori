//! Ambient media probing and Wine prefix choice initialization for [`SideloadDialog`].

use std::path::PathBuf;

use gpui_kit::{AppContext as _, Context, Entity, Window};
use irori_core::{GameId, Runner};
use irori_ui::backend;
use irori_ui::store_ports::sideload::SideloadApp;
use irori_ui::wine_choice::WineChoice;

use super::super::media_picker::{MediaKind, probe_slot};
use super::helpers::{game_overrides, sync_saved_sideload_overrides};
use super::{SideloadDialog, openers};

pub(super) fn persist_sideload_overrides(
    b: &irori_services::Backend,
    id: &GameId,
    modes: Option<Vec<irori_core::GameMode>>,
    saved_art: (bool, bool, bool),
    extra_art: (Option<String>, Option<String>, Option<String>),
    media: (Option<String>, Option<String>, Option<String>),
) {
    let mut own = game_overrides(b, id).unwrap_or_default();
    let clear_meta = irori_core::MetadataEdit {
        developer: own.developer.is_some().then_some(None),
        publisher: None,
        genres: own.genres.is_some().then_some(None),
    };
    let mut changed = sync_saved_sideload_overrides(&mut own, modes, saved_art);
    let (sq, wide, logo) = extra_art;
    if let Some(u) = sq {
        own.art_square = Some(u);
        changed = true;
    }
    if let Some(u) = wide {
        own.art_wide = Some(u);
        changed = true;
    }
    if let Some(u) = logo {
        own.art_logo = Some(u);
        changed = true;
    }
    let (preview_video, preview_audio, preview_audio_main_track) = media;
    if own.preview_video != preview_video {
        own.preview_video = preview_video;
        changed = true;
    }
    if own.preview_audio != preview_audio {
        own.set_preview_audio(preview_audio);
        changed = true;
    }
    let sanitized_main = own.preview_audio.as_ref().and_then(|_| {
        irori_core::game::sanitize_track_filename(preview_audio_main_track.as_deref())
    });
    if own.preview_audio_main_track != sanitized_main {
        own.preview_audio_main_track = sanitized_main;
        changed = true;
    }
    if changed {
        b.userdata.set_overrides(id, own);
    }
    if !clear_meta.is_empty() {
        b.userdata
            .set_metadata(std::slice::from_ref(id), &clear_meta);
    }
}

pub(super) fn init_wine_choice(
    editing: Option<&str>,
    existing: &SideloadApp,
    window: &mut Window,
    cx: &mut Context<SideloadDialog>,
) -> Option<Entity<WineChoice>> {
    (irori_core::HostPlatform::current() != irori_core::HostPlatform::Windows).then(|| {
        let stored = editing.and_then(|n| {
            Some((
                GameId::new(Runner::Sideload, n),
                crate::sideload_store(cx)?.game(n)?,
            ))
        });
        cx.new(|cx| match stored {
            Some((id, game)) => WineChoice::for_game(&id, &game, window, cx),
            None => {
                let mut choice =
                    WineChoice::new(&openers::new_app_prefix(&existing.title, cx), window, cx);
                if let Some(det) = existing
                    .executable
                    .as_deref()
                    .and_then(|p| openers::detected_non_shared_prefix(p, cx))
                {
                    choice.set_prefix(&det, window, cx);
                }
                choice
            }
        })
    })
}

impl SideloadDialog {
    pub(super) fn refresh_media_probes(&mut self, cx: &mut Context<Self>) {
        for kind in [MediaKind::Video, MediaKind::Audio] {
            let path = match kind {
                MediaKind::Video => self.s.preview_video.clone().unwrap_or_default(),
                MediaKind::Audio => self.s.preview_audio.clone().unwrap_or_default(),
            };
            let slot = match kind {
                MediaKind::Video => &mut self.s.video_probe,
                MediaKind::Audio => &mut self.s.audio_probe,
            };
            if slot.path == path {
                continue;
            }
            slot.path = path.clone();
            slot.info = None;
            slot.poster = None;
            slot.tracks.clear();
            if path.is_empty() {
                continue;
            }
            let b = backend(cx);
            let p = PathBuf::from(path.clone());
            let task = irori_ui::state::run_infallible(cx, probe_slot(b, kind, p));
            cx.spawn(async move |this, cx| {
                let Some((info, poster, tracks)) = task.await else {
                    return;
                };
                this.update(cx, |this, cx| {
                    let slot = match kind {
                        MediaKind::Video => &mut this.s.video_probe,
                        MediaKind::Audio => &mut this.s.audio_probe,
                    };
                    if slot.path == path {
                        (slot.info, slot.poster, slot.tracks) = (Some(info), poster, tracks);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }
}
