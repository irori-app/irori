//! Ambient media probing and Wine prefix choice initialization for [`SideloadDialog`].

use std::path::PathBuf;

use gpui_kit::{AppContext as _, Context, Entity, Window};
use irori_core::{GameId, Runner};
use irori_ui::backend;
use irori_ui::store_ports::sideload::SideloadApp;
use irori_ui::wine_choice::WineChoice;

use super::super::media_picker::MediaKind;
use super::{SideloadDialog, openers};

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
            if path.is_empty() {
                continue;
            }
            let b = backend(cx);
            let p = PathBuf::from(path.clone());
            let task = irori_ui::state::run_infallible(cx, async move {
                let info = b.probe_local_media(p.clone()).await;
                let poster = if kind == MediaKind::Video && info.exists {
                    b.video_poster(p)
                        .await
                        .ok()
                        .map(|x| x.to_string_lossy().into_owned())
                } else {
                    None
                };
                (info, poster)
            });
            cx.spawn(async move |this, cx| {
                let Some((info, poster)) = task.await else {
                    return;
                };
                this.update(cx, |this, cx| {
                    let slot = match kind {
                        MediaKind::Video => &mut this.s.video_probe,
                        MediaKind::Audio => &mut this.s.audio_probe,
                    };
                    if slot.path == path {
                        slot.info = Some(info);
                        slot.poster = poster;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }
}
