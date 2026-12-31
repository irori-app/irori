//! Extras tab: the files a store offers beside the game (GOG's offline
//! installers, patches, language packs and goodies such as manuals and
//! soundtracks), each downloadable into a folder of the game's own.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::util::format_bytes;
use irori_core::{ExtraFile, ExtraGroup, GameInfo};
use irori_services::{FileDownload, FileState, file_download_key};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::gliding_progress;
use irori_ui::style::{caption, panel};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::GamePage;
use super::ui::{load_failed, skeleton_lines, sm, xs};
use crate::i18n::platform_label;
use crate::load::Load;
use crate::ops;

/// Installer files that belong together: one platform, language and version.
type InstallerKey = (String, String, String);

impl GamePage {
    /// Fetch the list of extra files (once; the tab shows it from then on).
    pub(super) fn load_extras(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.extras, Load::Idle | Load::Failed(_)) {
            return;
        }
        self.extras = Load::Loading;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            let store = b
                .store(&id.runner)
                .ok_or_else(|| crate::i18n::store_unavailable(id.runner))?;
            store.extras(&id.app_name).await
        });
        self.spawn_task(
            task,
            |this, res, _, _| this.extras = Load::from_result(res.map(Arc::new)),
            window,
            cx,
        );
        cx.notify();
    }

    /// The folder this game's extras are saved in.
    fn extras_folder(&self, game: &GameInfo, cx: &App) -> PathBuf {
        let base = models(cx).settings.read(cx).app.extras_path.clone();
        PathBuf::from(base).join(irori_core::paths::sanitize(&game.title))
    }

    pub(super) fn render_extras(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = UiColors::of(cx).muted;
        let files = match &self.extras {
            Load::Idle | Load::Loading => {
                return skeleton_lines(&[None, None, Some(20.)], rems(2.));
            }
            Load::Failed(e) => {
                return load_failed(
                    "extras-retry",
                    Some(t("game.extras.load_failed")),
                    e.clone(),
                    t("game.extras.retry"),
                    None,
                    cx.listener(|this, _, window, cx| this.load_extras(window, cx)),
                    cx,
                );
            }
            Load::Ready(files) => files.clone(),
        };
        if files.is_empty() {
            return sm(t("game.extras.empty"), muted).into_any_element();
        }

        let folder = self.extras_folder(game, cx);
        let downloads: Vec<FileDownload> = models(cx).downloads.read(cx).files.clone();
        let id = self.id.clone();
        let state_of = |file: &ExtraFile| {
            let key = file_download_key(&id, file);
            downloads.iter().find(|d| d.key == key).cloned()
        };

        let mut sections: Vec<AnyElement> = vec![self.render_folder_bar(&folder, window, cx)];

        // Installers: one card per platform, language and version, with
        // every part listed and a button for all of them.
        let mut installers: BTreeMap<InstallerKey, Vec<&ExtraFile>> = BTreeMap::new();
        for f in files.iter().filter(|f| f.group == ExtraGroup::Installer) {
            let key = (
                f.platform
                    .map(|p| platform_label(p).to_string())
                    .unwrap_or_default(),
                f.language.clone().unwrap_or_default(),
                f.version.clone().unwrap_or_default(),
            );
            installers.entry(key).or_default().push(f);
        }
        if !installers.is_empty() {
            let cards: Vec<AnyElement> = installers
                .into_iter()
                .enumerate()
                .map(|(ix, ((platform, language, version), parts))| {
                    let heading = [platform, language, version]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let total: u64 = parts.iter().map(|f| f.size).sum();
                    let all: Vec<ExtraFile> = parts.iter().map(|f| (*f).clone()).collect();
                    let (game_id, dest) = (self.id.clone(), folder.clone());
                    let any_idle = parts.iter().any(|f| {
                        state_of(f).is_none_or(|d| !d.is_active() && d.state != FileState::Done)
                    });
                    panel(cx)
                        .gap_2()
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                .child(div().flex_1().min_w_0().font_semibold().child(heading))
                                .when(parts.len() > 1 && any_idle, |d| {
                                    d.child(
                                        Button::new(("extras-all", ix))
                                            .small()
                                            .outline()
                                            .icon(IconName::Download)
                                            .label(t_args(
                                                "game.extras.download_all",
                                                &[("size", &format_bytes(total))],
                                            ))
                                            .on_click(move |_, _, cx| {
                                                let b = backend(cx);
                                                for f in &all {
                                                    b.download_extra(
                                                        game_id.clone(),
                                                        f.clone(),
                                                        dest.clone(),
                                                    );
                                                }
                                            }),
                                    )
                                }),
                        )
                        .children(parts.iter().map(|f| {
                            let label = match f.part {
                                Some((part, count)) => t_args(
                                    "game.extras.part",
                                    &[("part", &part.to_string()), ("count", &count.to_string())],
                                ),
                                None => SharedString::from(f.name.clone()),
                            };
                            self.render_file_row(f, label, state_of(f), &folder, cx)
                        }))
                        .into_any_element()
                })
                .collect();
            sections.push(group(t("game.extras.group.installers"), cards, cx));
        }

        for (kind, title) in [
            (ExtraGroup::Patch, "game.extras.group.patches"),
            (ExtraGroup::LanguagePack, "game.extras.group.language_packs"),
            (ExtraGroup::Goodie, "game.extras.group.goodies"),
        ] {
            let rows: Vec<AnyElement> = files
                .iter()
                .filter(|f| f.group == kind)
                .map(|f| {
                    let mut label = f.name.clone();
                    if let Some((part, count)) = f.part {
                        label = format!("{label} · {part}/{count}");
                    }
                    if let Some(lang) = &f.language {
                        label = format!("{label} · {lang}");
                    }
                    self.render_file_row(f, label.into(), state_of(f), &folder, cx)
                })
                .collect();
            if !rows.is_empty() {
                let card = panel(cx).gap_2().children(rows).into_any_element();
                sections.push(group(t(title), vec![card], cx));
            }
        }

        v_flex().gap_6().children(sections).into_any_element()
    }

    /// Where files go, with buttons to open the folder and choose another.
    fn render_folder_bar(
        &self,
        folder: &std::path::Path,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = UiColors::of(cx).muted;
        let open = folder.to_path_buf();
        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .text_sm()
                    .text_color(muted)
                    .child(Icon::new(IconName::FolderOpen).small())
                    .child(div().min_w_0().truncate().child(t_args(
                        "game.extras.save_to",
                        &[("folder", &folder.display().to_string())],
                    ))),
            )
            .child(
                Button::new("extras-open-folder")
                    .ghost()
                    .small()
                    .label(t("game.extras.open_folder"))
                    .on_click(move |_, window, cx| {
                        irori_ui_dialogs::log_viewer::open_folder_async(
                            open.clone(),
                            t("game.ops.open_failed"),
                            window,
                            cx,
                        );
                    }),
            )
            .child(
                Button::new("extras-change-folder")
                    .ghost()
                    .small()
                    .label(t("game.extras.change_folder"))
                    .on_click(|_, window, cx| {
                        let pick = ops::pick_path(window, cx, true, t("game.extras.pick_folder"));
                        window
                            .spawn(cx, async move |cx| {
                                if let Some(dir) = pick.await {
                                    let _ = cx.update(|_, cx| {
                                        backend(cx).settings.update_app(|s| {
                                            s.extras_path = dir.to_string_lossy().into_owned()
                                        });
                                    });
                                }
                            })
                            .detach();
                    }),
            )
            .into_any_element()
    }

    /// One file: its name and size, then what can be done with it now.
    fn render_file_row(
        &self,
        file: &ExtraFile,
        label: SharedString,
        state: Option<FileDownload>,
        folder: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let muted = c.muted;
        let key = file_download_key(&self.id, file);
        let eid = |prefix: &str| ElementId::Name(format!("{prefix}:{key}").into());
        let start = {
            let (game_id, file, dest) = (self.id.clone(), file.clone(), folder.to_path_buf());
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                backend(cx).download_extra(game_id.clone(), file.clone(), dest.clone())
            }
        };
        let size = format_bytes(file.size);
        let action: AnyElement = match state.as_ref() {
            Some(s) if matches!(s.state, FileState::Queued | FileState::Running) => {
                let running = s.state == FileState::Running;
                let percent = (file.size > 0 && running)
                    .then(|| (s.downloaded as f32 / file.size as f32 * 100.0).clamp(0.0, 100.0));
                let cancel_key = key.clone();
                h_flex()
                    .gap_2()
                    .w(rems(18.))
                    .child(
                        div()
                            .flex_1()
                            .child(gliding_progress(eid("extra-progress"), percent)),
                    )
                    .child(
                        xs(
                            match percent {
                                Some(p) => format!("{p:.0}%").into(),
                                None => t("game.extras.queued"),
                            },
                            muted,
                        )
                        .w(rems(4.))
                        .text_right(),
                    )
                    .child(
                        Button::new(eid("extra-cancel"))
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .tooltip(t("game.extras.cancel"))
                            .on_click(move |_, _, cx| backend(cx).cancel_extra(&cancel_key)),
                    )
                    .into_any_element()
            }
            Some(s) if s.state == FileState::Done => {
                let path = s.path();
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(c.success)
                            .child(Icon::new(IconName::Check).xsmall())
                            .child(t("game.extras.done")),
                    )
                    .children(
                        path.clone()
                            .filter(|p| irori_services::manuals::is_supported_manual_ext(p))
                            .map(|open_path| {
                                Button::new(eid("extra-open"))
                                    .ghost()
                                    .xsmall()
                                    .label(t("game.manuals.open"))
                                    .on_click(move |_, window, cx| {
                                        irori_ui_dialogs::manuals::open_manual_path(
                                            open_path.clone(),
                                            window,
                                            cx,
                                        );
                                    })
                            }),
                    )
                    .children(path.map(|path| {
                        Button::new(eid("extra-show"))
                            .ghost()
                            .xsmall()
                            .label(t("game.extras.show"))
                            .on_click(move |_, _, cx| cx.reveal_path(&path))
                    }))
                    .into_any_element()
            }
            Some(s) if s.state == FileState::Failed => h_flex()
                .gap_2()
                .child(xs(t("game.extras.failed"), c.danger))
                .child(
                    Button::new(eid("extra-retry"))
                        .outline()
                        .xsmall()
                        .label(t("game.extras.retry"))
                        .on_click(start),
                )
                .into_any_element(),
            _ => Button::new(eid("extra-get"))
                .outline()
                .small()
                .icon(IconName::Download)
                .label(t("game.extras.download"))
                .on_click(start)
                .into_any_element(),
        };
        h_flex()
            .id(eid("extra"))
            .w_full()
            .gap_3()
            .py_1()
            .text_sm()
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                div()
                    .w(rems(6.))
                    .flex_shrink_0()
                    .text_right()
                    .text_color(muted)
                    .child(size),
            )
            .child(
                h_flex()
                    .w(rems(18.))
                    .flex_shrink_0()
                    .justify_end()
                    .child(action),
            )
            .into_any_element()
    }

    pub(super) fn load_ra_game_id(
        &mut self,
        reload_if_changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.id.runner != irori_core::Runner::Emulation {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::state::run_infallible(cx, async move {
            let settings = b.settings.clone();
            b.spawn_blocking(move || settings.game(&id).ra_game_id.filter(|v| *v > 0))
                .await
                .ok()
                .flatten()
        });
        self.spawn_task(
            task,
            move |this, next, window, cx| {
                let next = next.flatten();
                if std::mem::replace(&mut this.ra_game_id, next) != next && reload_if_changed {
                    this.load_achievements(window, cx);
                }
            },
            window,
            cx,
        );
    }
}

/// A titled group of cards.
fn group(title: SharedString, cards: Vec<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .gap_2()
        .child(caption(title, cx))
        .children(cards)
        .into_any_element()
}
