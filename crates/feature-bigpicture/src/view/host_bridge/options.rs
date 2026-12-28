//! Picker option builders and running-game / Ludusavi host callbacks for
//! [`super::BigPictureView`].

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, SharedString, Window};
use irori_core::GameId;
use irori_services_backups::BackupsServiceExt as _;
use irori_ui::i18n::{t, t_args};
use irori_ui_bigpicture::backdrop_style::{
    BACKDROP_OPACITY_PRESETS, BackdropBlur, backdrop_opacity_label,
};
use irori_ui_bigpicture::hooks::PickerOption;
use irori_ui_bigpicture::layout::HomeLayout;
use irori_ui_bigpicture::model::GameAction;
use irori_ui_bigpicture::row_helpers::slice_index;
use irori_ui_bigpicture::theme::looks::{LookPreset, cover_shape_label};
use irori_ui_bigpicture::theme::store::ThemeRef;
use irori_ui_bigpicture::theme::{CoverShape, ShelfKind, gallery};
use irori_ui_bigpicture::types::{EditorRow, InstallChoiceRow};

use super::super::BigPictureView;
use super::super::editor::{BACKDROP_KINDS, accent_options};

fn opt(label: SharedString, selected: bool) -> PickerOption {
    PickerOption {
        label,
        selected,
        ..Default::default()
    }
}

fn opt_sub(label: SharedString, subtitle: Option<SharedString>, selected: bool) -> PickerOption {
    PickerOption {
        label,
        subtitle,
        selected,
        ..Default::default()
    }
}

fn opt_dot(
    label: SharedString,
    dot: Option<gpui_kit::Hsla>,
    subtitle: Option<SharedString>,
    selected: bool,
) -> PickerOption {
    PickerOption {
        label,
        subtitle,
        dot,
        selected,
        ..Default::default()
    }
}

fn indexed_opts(
    labels: impl IntoIterator<Item = SharedString>,
    selected: usize,
) -> Vec<PickerOption> {
    labels
        .into_iter()
        .enumerate()
        .map(|(i, label)| opt(label, i == selected))
        .collect()
}

fn enum_opts<T: Copy + PartialEq>(
    items: &[T],
    current: T,
    label: impl Fn(T) -> SharedString,
) -> Vec<PickerOption> {
    items
        .iter()
        .copied()
        .map(|item| opt(label(item), item == current))
        .collect()
}

impl BigPictureView {
    fn run_running_game_action(
        &mut self,
        id: GameId,
        stop: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(game) = self.find_game(&id).cloned() {
            let act = if stop {
                GameAction::Stop
            } else {
                GameAction::BackToGame
            };
            self.run_game_action(act, game, None, false, window, cx);
        } else {
            if !stop {
                self.bg_grab = None;
            }
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                if stop {
                    if let Err(err) = b.stop(&id).await {
                        tracing::debug!(?err, "failed to stop running game");
                    }
                } else if let Err(err) = b.resume_game_from_background(&id).await {
                    tracing::debug!(?err, "failed to resume running game");
                }
                Ok::<_, anyhow::Error>(())
            })
            .detach();
        }
    }

    pub(crate) fn resume_running_game(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_running_game_action(id, false, window, cx);
    }

    pub(crate) fn stop_running_game(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_running_game_action(id, true, window, cx);
    }

    pub(crate) fn restart_running_game(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.bg_grab = None;
        let b = irori_ui::backend(cx);
        let Some(generation) = b
            .activity
            .snapshot()
            .get(&id)
            .filter(|e| e.controls())
            .map(|e| e.generation)
        else {
            return;
        };
        irori_ui::run(cx, async move {
            irori_ui_bigpicture::overlay_state::stop_and_wait(&b, &id, generation).await?;
            if let Err(err) = b.launch(&id, None, Vec::new()).await {
                tracing::debug!(?err, "restart_running_game launch failed");
            }
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn confirm_ludusavi_restore(
        &mut self,
        id: GameId,
        backup_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backup = self
            .page
            .as_ref()
            .filter(|p| p.id == id)
            .and_then(|p| p.extras.ludusavi_backups.as_ref())
            .and_then(|b| b.backups.get(backup_ix))
            .cloned();
        let Some(backup) = backup else {
            return;
        };
        let title = self.game_title_or_id(&id);
        if let Some(page) = self.page.as_mut() {
            page.ludusavi_busy = true;
        }
        window.push_notification(
            Notification::info(t("bigpicture.options.restore_started")).title(title.clone()),
            cx,
        );
        let b = irori_ui::backend(cx);
        let (target_id, backup_id) = (id.clone(), backup.id.clone());
        let task = irori_ui::run(cx, async move {
            let res = b.restore_saves(&target_id, &backup_id, false).await;
            let refreshed = b.ludusavi_backups(&target_id).await.ok();
            Ok::<_, anyhow::Error>((res, refreshed))
        });
        let ui_task = cx.spawn_in(window, async move |this, cx| {
            let Ok((res, refreshed)) = task.await else {
                return;
            };
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                if let Some(page) = this.page.as_mut()
                    && page.id == id
                {
                    page.ludusavi_busy = false;
                    if let Some(backups) = refreshed {
                        page.extras.ludusavi_backups = Some(backups);
                    }
                }
                let notif = match res {
                    Ok(done) => {
                        let size = irori_core::util::format_bytes(done.bytes);
                        Notification::success(t_args(
                            "bigpicture.options.restore_done",
                            &[("files", &done.files.to_string()), ("size", &size)],
                        ))
                    }
                    Err(err) => Notification::warning(t_args(
                        "bigpicture.options.restore_failed",
                        &[("error", &format!("{err:#}"))],
                    )),
                };
                window.push_notification(notif.title(title), cx);
                cx.notify();
            }) {
                tracing::debug!(?err, "ludusavi restore completion dropped");
            }
        });
        if let Some(page) = self.page.as_mut() {
            page._ludusavi_task = Some(ui_task);
        }
    }

    pub(crate) fn editor_choice_options(&self, row: EditorRow) -> Vec<PickerOption> {
        let Some(editor) = self.look.editor.as_ref() else {
            return Vec::new();
        };
        match row {
            EditorRow::Looks => LookPreset::ALL
                .into_iter()
                .map(|preset| {
                    let selected = editor.layout == preset.layout
                        && editor.draft.covers.shape == preset.cover_shape
                        && editor.source == ThemeRef::BuiltIn(preset.theme_id.into())
                        && editor.auto_accent == preset.auto_accent
                        && editor.expand_focused_cover == preset.expand_focused_cover;
                    opt_sub(preset.label(), Some(preset.description()), selected)
                })
                .collect(),
            EditorRow::Layout => HomeLayout::VISIBLE
                .into_iter()
                .map(|layout| {
                    let key = match layout {
                        HomeLayout::Shelves => "bigpicture.editor.layout_shelves_desc",
                        HomeLayout::Wall => "bigpicture.editor.layout_wall_desc",
                        HomeLayout::Compact => "bigpicture.editor.layout_compact_desc",
                        HomeLayout::Showcase => "bigpicture.editor.layout_showcase_desc",
                        HomeLayout::Dock => "bigpicture.editor.layout_dock_desc",
                        HomeLayout::Crossbar => "bigpicture.editor.layout_crossbar_desc",
                        HomeLayout::Tiles => "bigpicture.editor.layout_tiles_desc",
                        _ => "bigpicture.editor.layout_cinema_desc",
                    };
                    opt_sub(layout.label(), Some(t(key)), layout == editor.layout)
                })
                .collect(),
            EditorRow::CoverShape => CoverShape::ALL
                .into_iter()
                .map(|shape| opt(cover_shape_label(shape), shape == editor.draft.covers.shape))
                .collect(),
            EditorRow::Theme => self
                .look
                .choices()
                .into_iter()
                .map(|choice| {
                    let theme = self.look.find(&choice);
                    let name = theme
                        .as_ref()
                        .map(|th| SharedString::from(th.name.clone()))
                        .unwrap_or_else(|| SharedString::from(choice.setting()));
                    let (label, sub) = match &choice {
                        ThemeRef::BuiltIn(id) if id == gallery::DEFAULT_ID => (
                            t("bigpicture.editor.scheme_follow_app"),
                            Some(t("bigpicture.editor.scheme_follow_app_desc")),
                        ),
                        ThemeRef::BuiltIn(id) => (
                            name,
                            match id.as_str() {
                                "noir" => Some(t("bigpicture.editor.scheme_noir_desc")),
                                "hearth" => Some(t("bigpicture.editor.scheme_hearth_desc")),
                                "glacier" => Some(t("bigpicture.editor.scheme_glacier_desc")),
                                _ => None,
                            },
                        ),
                        ThemeRef::User(_) => (name, None),
                    };
                    let dot = theme
                        .as_ref()
                        .and_then(|th| th.palette.accent.or(th.palette.background))
                        .map(|a| a.hsla());
                    opt_dot(label, dot, sub, choice == editor.source)
                })
                .collect(),
            EditorRow::Accent => {
                let mut opts = Vec::with_capacity(14);
                opts.push(opt_dot(
                    t("bigpicture.editor.accent_auto"),
                    None,
                    None,
                    editor.auto_accent,
                ));
                opts.extend(accent_options().into_iter().map(|rgb_opt| {
                    let label = rgb_opt.map_or_else(
                        || t("bigpicture.editor.color_default"),
                        |rgb| SharedString::from(rgb.hex()),
                    );
                    opt_dot(
                        label,
                        rgb_opt.map(|rgb| rgb.hsla()),
                        None,
                        !editor.auto_accent && rgb_opt == editor.accent_override,
                    )
                }));
                opts
            }
            EditorRow::Backdrop => indexed_opts(
                BACKDROP_KINDS.into_iter().map(|kind| {
                    t(match kind {
                        "gradient" => "bigpicture.theme.background.gradient",
                        "solid" => "bigpicture.theme.background.solid",
                        _ => "bigpicture.theme.background.art",
                    })
                }),
                slice_index(&BACKDROP_KINDS, &editor.draft.background.kind()),
            ),
            EditorRow::BackdropBlur => BackdropBlur::ALL
                .into_iter()
                .map(|blur| {
                    opt_sub(
                        blur.label(),
                        Some(blur.description()),
                        blur == editor.backdrop_blur,
                    )
                })
                .collect(),
            EditorRow::BackdropOpacity => BACKDROP_OPACITY_PRESETS
                .into_iter()
                .map(|pct| opt(backdrop_opacity_label(pct), pct == editor.backdrop_opacity))
                .collect(),
            EditorRow::AnimatedArtwork => {
                irori_ui_bigpicture::animated_art::animated_artwork_options(editor.animated_artwork)
            }
            EditorRow::HomeShelves => ShelfKind::PRIMARY
                .into_iter()
                .map(|kind| opt(kind.label(), editor.draft.shelves.contains(&kind)))
                .collect(),
            EditorRow::ExpandCover
            | EditorRow::SoundPack
            | EditorRow::Reset
            | EditorRow::Delete => Vec::new(),
        }
    }

    pub(crate) fn install_choice_options(&self, row: InstallChoiceRow) -> Vec<PickerOption> {
        let Some(sheet) = self.install_sheet.as_ref() else {
            return Vec::new();
        };
        match row {
            InstallChoiceRow::Platform => enum_opts(&sheet.platforms, sheet.platform, |p| {
                SharedString::new_static(p.label())
            }),
            InstallChoiceRow::Language | InstallChoiceRow::Branch => sheet
                .info
                .as_ref()
                .map(|inf| {
                    let (list, cur) = if row == InstallChoiceRow::Language {
                        (&inf.languages, sheet.language_ix)
                    } else {
                        (&inf.branches, sheet.branch_ix)
                    };
                    indexed_opts(list.iter().map(|s| SharedString::from(s.clone())), cur)
                })
                .unwrap_or_default(),
        }
    }
}
