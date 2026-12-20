//! The "Music" dialog of a game's Options (`Overlay::Music`): its songs,
//! the main one first, to listen to, make the main song, or remove (to the
//! system's trash, after a second press), and adding songs through the 10-foot
//! file picker (one file, or every song in a folder). Without an ffmpeg
//! that can play sound here, it says so and offers the download where Irori
//! has one (Windows).
//!
//! The dialog's whole state lives in the overlay, as Big Picture keeps
//! nothing of it once closed. The songs are files in the game's music
//! folder (`irori_services::music`), read and changed off the UI thread.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_services::media::FfmpegStatus;
use irori_services::media::ffmpeg_download::Offer;
use irori_services::music::{self, Song};
use irori_ui::i18n::{t, t_args};

use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::view::file_picker::{FilePickerMode, FilePickerTarget};
use crate::view::overlay::step_index;
use crate::view::row_helpers::{bp_centered_overlay, bp_muted, bp_muted_xs};
use crate::view::tab_rail::bp_sheet_box;
use crate::view::{BigPictureView, Colors, Overlay};

/// What the file picker lists when adding music.
const SONG_FILES: FilePickerMode = FilePickerMode::OpenFile {
    extensions: music::SONG_SUFFIXES,
};

/// Where the file picker opened last time music was added, so the next
/// song from the same soundtrack is one press away.
#[derive(Default)]
struct LastMusicFolder(Option<PathBuf>);

impl gpui_kit::Global for LastMusicFolder {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MusicDialog {
    id: GameId,
    /// `None` until read from the disk.
    songs: Option<Vec<Song>>,
    ix: usize,
    /// The song asked to be removed once; a second press removes it.
    confirm_remove: Option<String>,
    /// Songs being added, removed, or made the main one.
    busy: bool,
    error: Option<SharedString>,
    ffmpeg: Option<FfmpegStatus>,
    download: Download,
}

/// Getting ffmpeg from the dialog: first what would be downloaded, to
/// show its size, then the download once the user agrees.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Download {
    Idle,
    Asking,
    Offered(Offer),
    Downloading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MusicRow {
    Song(usize),
    Add,
    DownloadFfmpeg,
}

impl MusicDialog {
    fn new(id: GameId) -> Self {
        Self {
            id,
            songs: None,
            ix: 0,
            confirm_remove: None,
            busy: false,
            error: None,
            ffmpeg: None,
            download: Download::Idle,
        }
    }

    fn songs(&self) -> &[Song] {
        self.songs.as_deref().unwrap_or_default()
    }

    /// The music can't be heard here for want of ffmpeg. On Windows the
    /// sound goes out through `waveOut`; elsewhere ffmpeg plays it too.
    fn ffmpeg_missing(&self) -> bool {
        self.ffmpeg
            .is_some_and(|f| !f.found || (!cfg!(windows) && !f.sound))
    }

    fn rows(&self) -> Vec<MusicRow> {
        let mut rows: Vec<MusicRow> = (0..self.songs().len()).map(MusicRow::Song).collect();
        rows.push(MusicRow::Add);
        if self.ffmpeg_missing() && self.ffmpeg.is_some_and(|f| f.can_download) {
            rows.push(MusicRow::DownloadFfmpeg);
        }
        rows
    }

    fn focused(&self) -> Option<MusicRow> {
        let rows = self.rows();
        rows.get(self.ix.min(rows.len().saturating_sub(1))).copied()
    }

    fn song(&self, ix: usize) -> Option<&Song> {
        self.songs().get(ix)
    }
}

impl BigPictureView {
    /// Open the Music dialog for `id`.
    pub(crate) fn open_music_dialog(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.overlay = Some(Overlay::Music(Box::new(MusicDialog::new(id.clone()))));
        self.manage_scroll.scroll_to_item(0);
        self.reload_game_songs(id, true, cx);
        cx.notify();
    }

    /// The open Music dialog, when it is `id`'s.
    fn music_dialog(&mut self, id: &GameId) -> Option<&mut MusicDialog> {
        match &mut self.overlay {
            Some(Overlay::Music(dialog)) if dialog.id == *id => Some(&mut **dialog),
            _ => None,
        }
    }

    /// Read `id`'s songs again (and, with `check_ffmpeg`, look for ffmpeg),
    /// for the dialog if open and the count on the Options row.
    pub(super) fn reload_game_songs(
        &mut self,
        id: GameId,
        check_ffmpeg: bool,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let read_id = id.clone();
        let task = irori_ui::run(cx, async move {
            let songs = b
                .spawn_blocking(move || music::game_songs(&read_id))
                .await?;
            let ffmpeg = if check_ffmpeg {
                Some(b.ffmpeg_status(false).await)
            } else {
                None
            };
            Ok((songs, ffmpeg))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                if let Ok((songs, _)) = &result
                    && let Some(page) = &mut this.page
                    && page.id == id
                {
                    page.extras.songs = songs.len();
                }
                if let Some(dialog) = this.music_dialog(&id) {
                    match result {
                        Ok((songs, ffmpeg)) => {
                            dialog.songs = Some(songs);
                            if ffmpeg.is_some() {
                                dialog.ffmpeg = ffmpeg;
                            }
                        }
                        Err(e) => {
                            dialog.songs = Some(Vec::new());
                            dialog.error = Some(format!("{e:#}").into());
                        }
                    }
                    dialog.busy = false;
                }
                cx.notify();
            }) {
                tracing::debug!("music dialog closed before its songs were read: {e:#}");
            }
        })
        .detach();
    }

    /// Run `change` on `id`'s songs off the UI thread, then show them again.
    /// `restart` starts the game's music over afterwards.
    fn change_game_music(
        &mut self,
        id: GameId,
        restart: bool,
        change: impl FnOnce(&GameId) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self.music_dialog(&id) {
            dialog.busy = true;
            dialog.error = None;
            dialog.confirm_remove = None;
        }
        let b = irori_ui::backend(cx);
        let change_id = id.clone();
        let task = irori_ui::run(cx, async move {
            b.spawn_blocking(move || change(&change_id)).await?
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                if restart {
                    crate::music::play_from(&id, None, cx);
                }
                if let Err(e) = result
                    && let Some(dialog) = this.music_dialog(&id)
                {
                    dialog.error = Some(t_args(
                        "bigpicture.music.failed",
                        &[("error", &format!("{e:#}"))],
                    ));
                }
                this.reload_game_songs(id, false, cx);
            }) {
                tracing::debug!("music dialog closed while its songs changed: {e:#}");
            }
        })
        .detach();
    }

    /// Copy `files` into `id`'s music, back from the file picker.
    pub(crate) fn add_game_music(
        &mut self,
        id: GameId,
        files: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if let Some(folder) = files.first().and_then(|f| f.parent()) {
            cx.set_global(LastMusicFolder(Some(folder.to_path_buf())));
        }
        self.open_music_dialog(id.clone(), cx);
        // Music starts over only when the game had none: a song playing
        // isn't cut for the ones added.
        let had_none = self
            .page
            .as_ref()
            .is_some_and(|p| p.id == id && p.extras.songs == 0);
        self.change_game_music(
            id,
            had_none,
            move |id| music::add_songs(id, &files).map(|_| ()),
            cx,
        );
    }

    fn open_music_picker(&mut self, id: GameId, cx: &mut Context<Self>) {
        let initial = cx
            .try_global::<LastMusicFolder>()
            .and_then(|last| last.0.clone())
            .unwrap_or_default();
        self.open_file_picker_with_mode(
            t("bigpicture.music.add_title"),
            initial,
            FilePickerTarget::AddMusic(id),
            SONG_FILES,
            cx,
        );
    }

    pub(crate) fn music_dialog_input(
        &mut self,
        mut dialog: MusicDialog,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = dialog.rows();
        if let Some(next) = step_index(dialog.ix, rows.len(), input) {
            dialog.ix = next;
            dialog.confirm_remove = None;
            self.manage_scroll.scroll_to_item(next);
            self.overlay = Some(Overlay::Music(Box::new(dialog)));
            cx.notify();
            return;
        }
        let id = dialog.id.clone();
        let focused = dialog.focused();
        let song = match focused {
            Some(MusicRow::Song(ix)) => dialog.song(ix).map(|s| s.file_name.clone()),
            _ => None,
        };
        match (input, focused) {
            (GamepadInput::Back, _) if dialog.confirm_remove.is_some() => {
                dialog.confirm_remove = None;
                self.overlay = Some(Overlay::Music(Box::new(dialog)));
            }
            (GamepadInput::Back | GamepadInput::Menu, _) => self.overlay = None,
            _ if dialog.busy => {}
            (GamepadInput::Confirm, Some(MusicRow::Song(_))) => {
                crate::music::play_from(&id, song, cx);
            }
            (GamepadInput::Confirm, Some(MusicRow::Add)) => self.open_music_picker(id, cx),
            (GamepadInput::Confirm, Some(MusicRow::DownloadFfmpeg)) => {
                self.ffmpeg_from_music_dialog(dialog, window, cx);
            }
            (GamepadInput::Alt, Some(MusicRow::Song(ix))) => {
                if let Some(song) = song.filter(|_| dialog.song(ix).is_some_and(|s| !s.main)) {
                    self.change_game_music(
                        id,
                        false,
                        move |id| music::set_main_song(id, &song),
                        cx,
                    );
                }
            }
            (GamepadInput::Search, Some(MusicRow::Song(_))) => {
                let Some(song) = song else { return };
                if dialog.confirm_remove.as_ref() == Some(&song) {
                    // The last song removed leaves the focus on the one above.
                    if dialog.ix + 1 == dialog.songs().len() {
                        dialog.ix = dialog.ix.saturating_sub(1);
                        self.overlay = Some(Overlay::Music(Box::new(dialog)));
                    }
                    // Nothing may read the song while it goes to the trash.
                    crate::music::hush(&id, cx);
                    self.change_game_music(id, true, move |id| music::remove_song(id, &song), cx);
                } else {
                    dialog.confirm_remove = Some(song);
                    self.overlay = Some(Overlay::Music(Box::new(dialog)));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Ask what the ffmpeg download would be, then download it on the
    /// second press, and look for it again.
    fn ffmpeg_from_music_dialog(
        &mut self,
        mut dialog: MusicDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = dialog.id.clone();
        let b = irori_ui::backend(cx);
        let offer = match std::mem::replace(&mut dialog.download, Download::Idle) {
            Download::Idle => None,
            Download::Offered(offer) => Some(offer),
            busy @ (Download::Asking | Download::Downloading) => {
                dialog.download = busy;
                return;
            }
        };
        dialog.download = if offer.is_some() {
            Download::Downloading
        } else {
            Download::Asking
        };
        dialog.error = None;
        self.overlay = Some(Overlay::Music(Box::new(dialog)));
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
            if let Err(e) = this.update(cx, |this, cx| {
                if let Some(dialog) = this.music_dialog(&id) {
                    dialog.download = Download::Idle;
                    match result {
                        Ok(Ok(offer)) => dialog.download = Download::Offered(offer),
                        Ok(Err(status)) => dialog.ffmpeg = Some(status),
                        Err(e) => {
                            dialog.error = Some(t_args(
                                "bigpicture.music.ffmpeg_failed",
                                &[("error", &format!("{e:#}"))],
                            ));
                        }
                    }
                    let last = dialog.rows().len().saturating_sub(1);
                    dialog.ix = dialog.ix.min(last);
                }
                cx.notify();
            }) {
                tracing::debug!("music dialog closed during the ffmpeg download: {e:#}");
            }
        })
        .detach();
    }

    pub(crate) fn music_dialog_hints(&self) -> Vec<(Vec<GamepadInput>, SharedString)> {
        let one = |input: GamepadInput, key: &str| (vec![input], t(key));
        let Some(Overlay::Music(dialog)) = &self.overlay else {
            return Vec::new();
        };
        if dialog.confirm_remove.is_some() {
            return vec![
                one(GamepadInput::Search, "bigpicture.music.to_trash"),
                one(GamepadInput::Back, "bigpicture.hint.cancel"),
            ];
        }
        let mut hints = match dialog.focused() {
            Some(MusicRow::Song(ix)) => {
                let mut hints = vec![one(GamepadInput::Confirm, "bigpicture.music.listen")];
                if dialog.song(ix).is_some_and(|s| !s.main) {
                    hints.push(one(GamepadInput::Alt, "bigpicture.music.make_main"));
                }
                hints.push(one(GamepadInput::Search, "bigpicture.music.remove"));
                hints
            }
            Some(MusicRow::Add | MusicRow::DownloadFfmpeg) => {
                vec![one(GamepadInput::Confirm, "bigpicture.hint.select")]
            }
            None => Vec::new(),
        };
        hints.push(one(GamepadInput::Back, "bigpicture.hint.close"));
        hints
    }

    pub(crate) fn render_music_dialog(
        &self,
        dialog: MusicDialog,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self.game_title_or_id(&dialog.id);
        let rows = dialog.rows();
        let ix = dialog.ix.min(rows.len().saturating_sub(1));
        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| self.music_row(&dialog, row, i, i == ix, c, cx))
            .collect();
        let count = match dialog.songs.as_ref().map(Vec::len) {
            None => t("bigpicture.music.loading"),
            Some(count) => song_count(count),
        };
        let notes = self.music_notes(&dialog, cx);

        let sheet = bp_sheet_box(
            "bp-music-dialog",
            Role::Dialog,
            t("bigpicture.music.title"),
            36.0,
            m.width - 2.0 * m.gutter,
            c,
        )
        .max_h(rems((m.height - 6.0).max(20.0)))
        .p_6()
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_2xl()
                        .font_bold()
                        .child(t("bigpicture.music.title")),
                )
                .child(bp_muted(format!("{title} · {count}").into(), c).truncate()),
        )
        .children(notes.into_iter().map(|note| bp_muted_xs(note, c)))
        .when_some(dialog.error.clone(), |d, error| {
            d.child(div().text_xs().text_color(c.danger).child(error))
        })
        .when(dialog.songs.as_ref().is_some_and(Vec::is_empty), |d| {
            d.child(bp_muted(t("bigpicture.music.empty"), c))
        })
        .child(
            v_flex()
                .id("bp-music-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.manage_scroll)
                .w_full()
                .gap_1p5()
                .children(row_els),
        );
        bp_centered_overlay("bp-music-dialog-in", sheet.into_any_element())
    }

    /// Why the music may not be heard, above the list.
    fn music_notes(&self, dialog: &MusicDialog, cx: &App) -> Vec<SharedString> {
        let mut notes = Vec::new();
        if !irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .big_picture
            .game_music
        {
            notes.push(t("bigpicture.music.disabled"));
        }
        if let Some(ffmpeg) = dialog.ffmpeg.filter(|_| dialog.ffmpeg_missing()) {
            notes.push(t(if !ffmpeg.found && ffmpeg.can_download {
                "bigpicture.music.ffmpeg_download_note"
            } else if !ffmpeg.found {
                "bigpicture.music.ffmpeg_install_note"
            } else {
                "bigpicture.music.ffmpeg_no_sound_note"
            }));
        }
        notes
    }

    fn music_row(
        &self,
        dialog: &MusicDialog,
        row: MusicRow,
        i: usize,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (icon, label, danger, loading) = match row {
            MusicRow::Song(ix) => {
                let Some(song) = dialog.song(ix) else {
                    return div().into_any_element();
                };
                let removing = dialog.confirm_remove.as_deref() == Some(song.file_name.as_str());
                let name = song_title(&song.file_name);
                let label: SharedString = if removing {
                    t_args("bigpicture.music.remove_confirm", &[("name", name)])
                } else if song.main {
                    format!("{name} · {}", t("bigpicture.music.main")).into()
                } else {
                    name.to_owned().into()
                };
                let icon = if removing {
                    IconName::Trash
                } else if song.main {
                    IconName::Star
                } else {
                    IconName::Music
                };
                (icon, label, removing, dialog.busy && focused)
            }
            MusicRow::Add => (IconName::Plus, t("bigpicture.music.add"), false, false),
            MusicRow::DownloadFfmpeg => {
                let label = match &dialog.download {
                    Download::Offered(offer) => t_args(
                        "bigpicture.music.ffmpeg_confirm",
                        &[(
                            "size",
                            &offer
                                .size
                                .map(irori_core::util::format_bytes)
                                .unwrap_or_else(|| "?".to_owned()),
                        )],
                    ),
                    Download::Downloading => t("bigpicture.music.ffmpeg_downloading"),
                    Download::Idle | Download::Asking => t("bigpicture.music.ffmpeg_download"),
                };
                let loading = matches!(dialog.download, Download::Asking | Download::Downloading);
                (IconName::Download, label, false, loading)
            }
        };
        let id = dialog.id.clone();
        Self::overlay_row(
            SharedString::from(format!("bp-music-row-{i}")),
            icon,
            label,
            focused,
            danger,
            loading,
            c,
            move |this, window, cx| {
                if let Some(dialog) = this.music_dialog(&id) {
                    dialog.ix = i;
                    let dialog = dialog.clone();
                    this.music_dialog_input(dialog, GamepadInput::Confirm, window, cx);
                }
            },
            cx,
        )
    }
}

/// A song as the dialog names it: its file name without the extension.
fn song_title(file_name: &str) -> &str {
    std::path::Path::new(file_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(file_name)
}

/// "1 song", "12 songs", "No songs".
pub(crate) fn song_count(count: usize) -> SharedString {
    match count {
        0 => t("bigpicture.music.no_songs"),
        1 => t("bigpicture.music.count_one"),
        _ => t_args("bigpicture.music.count", &[("count", &count.to_string())]),
    }
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;

    use super::*;

    fn dialog(songs: &[&str], ffmpeg: FfmpegStatus) -> MusicDialog {
        let mut dialog = MusicDialog::new(GameId::new(Runner::Steam, "620"));
        dialog.songs = Some(
            songs
                .iter()
                .enumerate()
                .map(|(ix, name)| Song {
                    file_name: (*name).to_owned(),
                    main: ix == 0,
                })
                .collect(),
        );
        dialog.ffmpeg = Some(ffmpeg);
        dialog
    }

    const WORKING: FfmpegStatus = FfmpegStatus {
        found: true,
        sound: true,
        can_download: false,
    };

    #[test]
    fn songs_come_first_then_adding() {
        let dialog = dialog(&["a.mp3", "b.mp3"], WORKING);
        assert_eq!(
            dialog.rows(),
            [MusicRow::Song(0), MusicRow::Song(1), MusicRow::Add]
        );
        assert_eq!(dialog.focused(), Some(MusicRow::Song(0)));
        let empty = self::dialog(&[], WORKING);
        assert_eq!(empty.rows(), [MusicRow::Add], "nothing to listen to yet");
    }

    #[test]
    fn ffmpeg_is_offered_only_where_it_is_missing_and_can_be_downloaded() {
        let missing = FfmpegStatus {
            found: false,
            sound: false,
            can_download: true,
        };
        let with_download = dialog(&["a.mp3"], missing);
        assert!(with_download.ffmpeg_missing());
        assert_eq!(with_download.rows().last(), Some(&MusicRow::DownloadFfmpeg));

        let elsewhere = dialog(
            &["a.mp3"],
            FfmpegStatus {
                can_download: false,
                ..missing
            },
        );
        assert!(elsewhere.ffmpeg_missing());
        assert!(!elsewhere.rows().contains(&MusicRow::DownloadFfmpeg));

        assert!(!dialog(&["a.mp3"], WORKING).ffmpeg_missing());
        // Windows plays the music itself; elsewhere ffmpeg must play sound.
        let silent = dialog(
            &["a.mp3"],
            FfmpegStatus {
                sound: false,
                ..WORKING
            },
        );
        assert_eq!(silent.ffmpeg_missing(), !cfg!(windows));
    }

    #[test]
    fn a_song_count_reads_naturally() {
        crate::register_catalogs();
        irori_ui::i18n::set_language("en");
        assert_eq!(song_count(0), "No songs");
        assert_eq!(song_count(1), "1 song");
        assert_eq!(song_count(12), "12 songs");
    }
}
