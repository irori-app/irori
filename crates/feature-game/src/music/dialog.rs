//! "Music…": a game's songs on the desktop. Songs are dropped on the dialog
//! (files, or a folder for the songs directly inside it) or picked with
//! "Browse…", and Irori keeps its own copies. Each song can be listened to
//! while the dialog is open, made the main song (it plays first in Big
//! Picture), or removed to the system's trash after a confirmation on its
//! row. Without an ffmpeg that can play sound it says so, and offers the
//! download where Irori has one (Windows).
//!
//! The songs live in the game's music folder (`irori_services::music`);
//! everything that touches it runs off the UI thread.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Window, div,
};
use irori_core::GameId;
use irori_services::media::FfmpegStatus;
use irori_services::media::ffmpeg_download::Offer;
use irori_services::music::{self, GameMusic, Song};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, close_modal_button, modal_footer};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::choice::{muted_xs, open_entity_modal};
use crate::music::song_title;
use crate::ops::title_of;

/// Open "Music…" for `id`.
pub fn open_music_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let title = title_of(&id, cx);
    super::page_music::dialog_opened(&id, cx);
    let dialog = cx.new(|cx| MusicDialog::new(id, cx));
    open_entity_modal(
        t_args("game.music.dialog_title", &[("title", &title)]),
        34.0,
        dialog,
        window,
        cx,
    );
}

/// Getting ffmpeg: first what would be downloaded, to show its size, then
/// the download once the user agrees.
enum Download {
    Idle,
    Asking,
    Offered(Offer),
    Downloading,
}

struct MusicDialog {
    id: GameId,
    /// `None` until read from the disk.
    songs: Option<Vec<Song>>,
    /// Songs being added, removed, or made the main one.
    busy: bool,
    error: Option<SharedString>,
    /// The song asked to be removed, waiting for the confirmation.
    confirm_remove: Option<String>,
    /// The song listened to, and its music: dropping it fades it out, so
    /// closing the dialog stops it.
    listening: Option<(String, GameMusic)>,
    ffmpeg: Option<FfmpegStatus>,
    download: Download,
}

impl MusicDialog {
    fn new(id: GameId, cx: &mut Context<Self>) -> Self {
        let mut dialog = Self {
            id,
            songs: None,
            busy: false,
            error: None,
            confirm_remove: None,
            listening: None,
            ffmpeg: None,
            download: Download::Idle,
        };
        dialog.reload(true, cx);
        cx.on_release(|dialog, cx| super::page_music::dialog_closed(&dialog.id, cx))
            .detach();
        dialog
    }

    /// The music can't be heard here for want of ffmpeg. On Windows the
    /// sound goes out through `waveOut`; elsewhere ffmpeg plays it too.
    fn ffmpeg_missing(&self) -> bool {
        self.ffmpeg
            .is_some_and(|f| !f.found || (!cfg!(windows) && !f.sound))
    }

    /// Read the songs again (and, with `check_ffmpeg`, look for ffmpeg).
    fn reload(&mut self, check_ffmpeg: bool, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            let songs = b.spawn_blocking(move || music::game_songs(&id)).await?;
            let ffmpeg = if check_ffmpeg {
                Some(b.ffmpeg_status(false).await)
            } else {
                None
            };
            Ok((songs, ffmpeg))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            // A closed dialog has nothing left to show.
            this.update(cx, |this, cx| {
                match result {
                    Ok((songs, ffmpeg)) => {
                        this.songs = Some(songs);
                        if ffmpeg.is_some() {
                            this.ffmpeg = ffmpeg;
                        }
                    }
                    Err(e) => {
                        this.songs = Some(Vec::new());
                        this.error = Some(format!("{e:#}").into());
                    }
                }
                this.busy = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Run `change` on the songs off the UI thread, then show them again.
    fn change(
        &mut self,
        change: impl FnOnce(&GameId) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.error = None;
        self.confirm_remove = None;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(
            cx,
            async move { b.spawn_blocking(move || change(&id)).await? },
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            // A closed dialog has nothing left to show.
            this.update(cx, |this, cx| {
                if let Err(e) = result {
                    this.error = Some(t_args("game.music.failed", &[("error", &format!("{e:#}"))]));
                }
                this.reload(false, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Copy dropped or picked files, and the songs of dropped folders.
    fn add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() || self.busy {
            return;
        }
        self.change(move |id| music::add_songs(id, &paths).map(|_| ()), cx);
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("game.music.browse_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            // A closed dialog has nothing left to show.
            this.update(cx, |this, cx| match picked {
                Ok(Ok(paths)) => this.add(paths.unwrap_or_default(), cx),
                Ok(Err(e)) => {
                    this.error = Some(format!("{e:#}").into());
                    cx.notify();
                }
                // Cancelled.
                Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    /// Listen to `song`, or stop it when it is the one playing.
    fn toggle_listen(&mut self, song: String, cx: &mut Context<Self>) {
        let again = self.listening.as_ref().is_some_and(|(now, _)| *now == song);
        // Dropping the music playing fades it out.
        self.listening = None;
        if !again {
            let volume = models(cx).settings.read(cx).app.big_picture.music_gain();
            let music = backend(cx).play_game_music(&self.id, Some(song.clone()), volume, false);
            self.listening = Some((song, music));
        }
        cx.notify();
    }

    fn make_main(&mut self, song: String, cx: &mut Context<Self>) {
        self.change(move |id| music::set_main_song(id, &song), cx);
    }

    fn remove(&mut self, song: String, cx: &mut Context<Self>) {
        // Nothing may read the song while it goes to the trash.
        self.listening = None;
        self.change(move |id| music::remove_song(id, &song), cx);
    }

    /// Ask what the ffmpeg download would be, then download it on the
    /// second click, and look for it again.
    fn download_ffmpeg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offer = match std::mem::replace(&mut self.download, Download::Idle) {
            Download::Idle => None,
            Download::Offered(offer) => Some(offer),
            busy @ (Download::Asking | Download::Downloading) => {
                self.download = busy;
                return;
            }
        };
        self.download = if offer.is_some() {
            Download::Downloading
        } else {
            Download::Asking
        };
        self.error = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            match offer {
                None => b.ffmpeg_download_offer().await.map(Ok),
                Some(offer) => {
                    b.download_ffmpeg(&offer).await?;
                    Ok(Err(b.ffmpeg_status(false).await))
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            // A closed dialog has nothing left to show.
            this.update(cx, |this, cx| {
                this.download = Download::Idle;
                match result {
                    Ok(Ok(offer)) => this.download = Download::Offered(offer),
                    Ok(Err(status)) => this.ffmpeg = Some(status),
                    Err(e) => {
                        this.error = Some(t_args(
                            "game.music.ffmpeg_failed",
                            &[("error", &format!("{e:#}"))],
                        ));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Why the music may not be heard, above everything else.
    fn render_notes(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut notes = Vec::new();
        if !models(cx).settings.read(cx).app.big_picture.game_music {
            notes.push(muted_xs(t("game.music.disabled"), cx).into_any_element());
        }
        let Some(ffmpeg) = self.ffmpeg.filter(|_| self.ffmpeg_missing()) else {
            return notes;
        };
        let note = t(if !ffmpeg.found && ffmpeg.can_download {
            "game.music.ffmpeg_download_note"
        } else if !ffmpeg.found {
            "game.music.ffmpeg_install_note"
        } else {
            "game.music.ffmpeg_no_sound_note"
        });
        let button = (!ffmpeg.found && ffmpeg.can_download).then(|| {
            let label = match &self.download {
                Download::Offered(offer) => t_args(
                    "game.music.ffmpeg_confirm",
                    &[(
                        "size",
                        &offer
                            .size
                            .map(irori_core::util::format_bytes)
                            .unwrap_or_else(|| "?".to_owned()),
                    )],
                ),
                Download::Downloading => t("game.music.ffmpeg_downloading"),
                Download::Idle | Download::Asking => t("game.music.ffmpeg_download"),
            };
            CapsuleBtn {
                icon: Some(IconName::Download),
                loading: matches!(self.download, Download::Asking | Download::Downloading),
                on_click: Some(Box::new(
                    cx.listener(|this, _, window, cx| this.download_ffmpeg(window, cx)),
                )),
                label: Some(label),
                ..CapsuleBtn::new("music-ffmpeg".into(), CapsuleBtnVariant::Outline)
            }
        });
        notes.push(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(UiColors::of(cx).warn_fg)
                        .child(note),
                )
                .children(button)
                .into_any_element(),
        );
        notes
    }

    fn render_drop_zone(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = UiColors::of(cx);
        let (primary, drop_bg) = (colors.primary, colors.primary.opacity(0.08));
        surface_box(cx)
            .id("music-drop")
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .py_5()
            .px_4()
            .border_dashed()
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(primary).bg(drop_bg)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add(paths.paths().to_vec(), cx);
            }))
            .child(Icon::new(IconName::Music).text_color(colors.muted))
            .child(div().text_sm().font_medium().child(t("game.music.drop")))
            .child(muted_xs(t("game.music.drop_hint"), cx))
            .child(CapsuleBtn {
                icon: Some(IconName::FolderOpen),
                disabled: self.busy,
                on_click: Some(Box::new(
                    cx.listener(|this, _, window, cx| this.browse(window, cx)),
                )),
                ..CapsuleBtn::outline("music-browse", t("game.music.browse"))
            })
            .into_any_element()
    }

    fn render_song(&self, ix: usize, song: &Song, cx: &mut Context<Self>) -> AnyElement {
        let colors = UiColors::of(cx);
        let name = song_title(&song.file_name).to_owned();
        let file = song.file_name.clone();
        let listening = self
            .listening
            .as_ref()
            .is_some_and(|(now, _)| *now == song.file_name);
        let icon_btn = |id: &'static str, icon, label: SharedString| CapsuleBtn {
            icon: Some(icon),
            size: Size::XSmall,
            compact: true,
            tooltip: Some(label.clone()),
            a11y_label: Some(label),
            disabled: self.busy,
            ..CapsuleBtn::new((id, ix).into(), CapsuleBtnVariant::Ghost)
        };
        let actions: Vec<AnyElement> = if self.confirm_remove.as_ref() == Some(&song.file_name) {
            let remove_file = file.clone();
            vec![
                div()
                    .text_xs()
                    .text_color(colors.danger)
                    .child(t("game.music.remove_question"))
                    .into_any_element(),
                CapsuleBtn {
                    size: Size::XSmall,
                    on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                        this.remove(remove_file.clone(), cx);
                    }))),
                    ..CapsuleBtn::danger("music-remove-yes", t("game.music.to_trash"))
                }
                .into_any_element(),
                CapsuleBtn {
                    size: Size::XSmall,
                    on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.confirm_remove = None;
                        cx.notify();
                    }))),
                    ..CapsuleBtn::ghost("music-remove-no", t("game.music.cancel"))
                }
                .into_any_element(),
            ]
        } else {
            let (listen_file, main_file, remove_file) = (file.clone(), file.clone(), file);
            let (listen_icon, listen_label) = if listening {
                (IconName::Square, t("game.music.stop"))
            } else {
                (IconName::Play, t("game.music.listen"))
            };
            let mut actions = vec![
                CapsuleBtn {
                    on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                        this.toggle_listen(listen_file.clone(), cx);
                    }))),
                    disabled: false,
                    ..icon_btn("music-listen", listen_icon, listen_label)
                }
                .into_any_element(),
            ];
            if !song.main {
                actions.push(
                    CapsuleBtn {
                        on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                            this.make_main(main_file.clone(), cx);
                        }))),
                        ..icon_btn("music-main", IconName::Star, t("game.music.make_main"))
                    }
                    .into_any_element(),
                );
            }
            actions.push(
                CapsuleBtn {
                    on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                        this.confirm_remove = Some(remove_file.clone());
                        cx.notify();
                    }))),
                    ..icon_btn("music-remove", IconName::Trash, t("game.music.remove"))
                }
                .into_any_element(),
            );
            actions
        };
        surface_box(cx)
            .flex()
            .w_full()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .child(
                Icon::new(if song.main {
                    IconName::Star
                } else {
                    IconName::Music
                })
                .small()
                .text_color(if song.main {
                    colors.primary
                } else {
                    colors.muted
                }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_medium().truncate().child(name))
                    .when(song.main, |d| d.child(muted_xs(t("game.music.main"), cx))),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .children(actions),
            )
            .into_any_element()
    }
}

impl Render for MusicDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let notes = self.render_notes(cx);
        let drop_zone = self.render_drop_zone(cx);
        let list: AnyElement = match self.songs.clone() {
            None => muted_xs(t("game.music.loading"), cx).into_any_element(),
            Some(songs) if songs.is_empty() => {
                muted_xs(t("game.music.empty"), cx).into_any_element()
            }
            Some(songs) => v_flex()
                .gap_1p5()
                .children(
                    songs
                        .iter()
                        .enumerate()
                        .map(|(ix, song)| self.render_song(ix, song, cx)),
                )
                .into_any_element(),
        };
        let count = self
            .songs
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| song_count(s.len()));
        let id = self.id.clone();
        let open_folder = CapsuleBtn {
            icon: Some(IconName::FolderOpen),
            on_click: Some(Box::new(move |_, window: &mut Window, cx: &mut App| {
                super::open_music_folder(&id, window, cx);
            })),
            ..CapsuleBtn::ghost("music-open-folder", t("game.menu.music_folder"))
        };
        v_flex()
            .gap_3()
            .children(notes)
            .child(drop_zone)
            .when_some(self.error.clone(), |c, error| {
                c.child(div().text_xs().text_color(colors.danger).child(error))
            })
            .when_some(count, |c, count| c.child(muted_xs(count, cx)))
            .child(list)
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .child(modal_footer(
                        None,
                        vec![
                            open_folder.into_any_element(),
                            close_modal_button("music-done", t("game.details.done")),
                        ],
                        cx,
                    )),
            )
    }
}

/// A song as the dialog names it: its file name without the extension.
/// "1 song", "12 songs", "No songs".
fn song_count(count: usize) -> SharedString {
    match count {
        0 => t("game.music.no_songs"),
        1 => t("game.music.count_one"),
        _ => t_args("game.music.count", &[("count", &count.to_string())]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_named_without_their_extension() {
        assert_eq!(song_title("01 Main Theme.mp3"), "01 Main Theme");
        assert_eq!(song_title("no extension"), "no extension");
        assert_eq!(song_title("Disc 1.Intro.flac"), "Disc 1.Intro");
    }
}
