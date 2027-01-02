//! Menu (`Now playing`), Achievements, Notes, Captures, and inline Keyboard
//! (OSK) logic and render helpers for the in-game overlay drawer.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::journal::JournalEntry;
use irori_services_media_tuning::MediaTuningServiceExt as _;
use irori_ui::i18n::{t, t_args};

use super::OverlayDrawerView;
use super::state::{DrawerItem, DrawerPane, DrawerRow, OskPurpose, SectionHeader};
use crate::gamepad::{GamepadInput, InputOwner};
use crate::overlay::PendingBpDest;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::osk::{OskKey, OskLayer, OskOutcome, OskState};
use irori_ui_bigpicture::row_helpers::{
    bp_art_box, bp_chip, bp_h_box, bp_muted_xs, bp_selectable_style, bp_v_box,
};

impl OverlayDrawerView {
    pub(super) fn menu_root_items(&self) -> Vec<DrawerItem> {
        let mut items = vec![DrawerItem::plain(DrawerRow::Resume)];
        let mut quick = self.session_shortcuts();
        let captures_pinned = quick.iter().any(|item| item.row == DrawerRow::OpenCaptures);
        if let Some(item) = quick.first_mut() {
            item.section = Some(SectionHeader::Favorites);
            items.extend(quick);
        } else {
            items.push(DrawerItem::headed(
                SectionHeader::Favorites,
                DrawerRow::EditFavorites,
            ));
        }
        let tools = [
            DrawerRow::OpenCaptures,
            DrawerRow::OpenAchievements,
            DrawerRow::OpenNotes,
            DrawerRow::OpenKeyboard,
        ];
        items.extend(
            tools
                .into_iter()
                .skip(usize::from(captures_pinned))
                .enumerate()
                .map(|(i, row)| {
                    if i == 0 {
                        DrawerItem::headed(SectionHeader::Tools, row)
                    } else {
                        DrawerItem::plain(row)
                    }
                }),
        );
        if !items.iter().any(|i| i.row == DrawerRow::EditFavorites) {
            items.push(DrawerItem::plain(DrawerRow::EditFavorites));
        }
        items.extend([
            DrawerItem::headed(SectionHeader::Navigation, DrawerRow::PromoteHome),
            DrawerItem::plain(DrawerRow::PromoteLibrary),
            DrawerItem::plain(DrawerRow::PromoteMods),
            DrawerItem::headed(SectionHeader::Danger, DrawerRow::StopGame),
        ]);
        items
    }

    pub(super) fn notes_subpane_items(&self) -> Vec<DrawerItem> {
        vec![
            DrawerItem::plain(DrawerRow::AddNote),
            DrawerItem::plain(DrawerRow::TogglePhysicalKeyboard),
        ]
    }

    pub(super) fn captures_subpane_items(&self) -> Vec<DrawerItem> {
        let mut items = vec![DrawerItem::plain(DrawerRow::TakeScreenshot)];
        if cfg!(target_os = "linux") {
            items.push(DrawerItem::plain(DrawerRow::SaveClip));
        }
        items.push(DrawerItem::plain(DrawerRow::MarkMoment));
        items
    }

    pub(super) fn open_keyboard(&mut self, purpose: OskPurpose, cx: &mut Context<Self>) {
        self.osk = OskState::default();
        self.osk_text.clear();
        self.stack.push(DrawerPane::Keyboard(purpose));
        (self.on_lease_owner)(InputOwner::LiveOsk);
        cx.notify();
    }

    pub(super) fn close_keyboard(&mut self, commit: bool, cx: &mut Context<Self>) {
        let purpose = match self.stack.current() {
            DrawerPane::Keyboard(p) => p,
            _ => return,
        };
        if commit {
            self.commit_osk_text(purpose, cx);
        }
        self.set_physical_keyboard(false, cx);
        self.stack.pop();
        (self.on_lease_owner)(InputOwner::OverlayDrawer);
        cx.notify();
    }

    fn commit_osk_text(&mut self, purpose: OskPurpose, cx: &mut Context<Self>) {
        let text = self.osk_text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        match purpose {
            OskPurpose::QuickText => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.set_status(t("bigpicture.overlay.drawer.copied_clipboard"), false, cx);
            }
            OskPurpose::NewNote => {
                let now = chrono::Local::now();
                let today = now.date_naive();
                let entry = JournalEntry {
                    time: Some(now.time()),
                    text,
                    ..JournalEntry::default()
                };
                self.notes.insert(0, (today, entry.clone()));
                let game_id = self.game_id.clone();
                let b = irori_ui::backend(cx);
                irori_ui::state::enqueue(cx, async move {
                    b.userdata.set_journal_entry(&game_id, today, entry);
                });
                self.set_status(t("bigpicture.overlay.drawer.note_saved"), false, cx);
            }
        }
        self.osk_text.clear();
    }

    pub(super) fn handle_osk_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        if input == GamepadInput::Guide {
            // Close directly without toggling LayerShell keyboard interactivity
            // back to None (which would open a throwaway surface just to close it).
            self.physical_keyboard = false;
            (self.on_close)(cx);
            return;
        }
        // In the standalone overlay OSK there is no search grid above row 0;
        // keep focus on row 0 instead of cancelling and discarding typed text.
        if input == GamepadInput::Up && self.osk.row == 0 {
            return;
        }
        let outcome = self.osk.handle_input(input, &mut self.osk_text);
        match outcome {
            OskOutcome::CloseToGrid => {
                let commit = matches!(input, GamepadInput::Confirm);
                self.close_keyboard(commit, cx);
            }
            OskOutcome::QueryChanged | OskOutcome::LayerChanged | OskOutcome::Moved => {
                cx.notify();
            }
            OskOutcome::SpecialKey(OskKey::Enter) => {
                self.close_keyboard(true, cx);
            }
            OskOutcome::SpecialKey(OskKey::Escape) => {
                self.close_keyboard(false, cx);
            }
            OskOutcome::SpecialKey(_) | OskOutcome::None => {}
        }
    }

    pub(super) fn handle_menu_or_game_action(
        &mut self,
        row: &DrawerRow,
        cx: &mut Context<Self>,
    ) -> bool {
        match row {
            DrawerRow::Resume => {
                (self.on_close)(cx);
                true
            }
            DrawerRow::OpenKeyboard => {
                self.open_keyboard(OskPurpose::QuickText, cx);
                true
            }
            DrawerRow::OpenAchievements => {
                self.stack.push(DrawerPane::Achievements);
                self.scroll.scroll_to_item(0);
                self.refresh_achievements(cx);
                cx.notify();
                true
            }
            DrawerRow::OpenNotes => {
                self.stack.push(DrawerPane::Notes);
                self.scroll.scroll_to_item(0);
                self.refresh_notes(cx);
                cx.notify();
                true
            }
            DrawerRow::OpenCaptures => {
                self.stack.push(DrawerPane::Captures);
                self.scroll.scroll_to_item(0);
                self.refresh_captures(cx);
                cx.notify();
                true
            }
            DrawerRow::AddNote => {
                self.open_keyboard(OskPurpose::NewNote, cx);
                true
            }
            DrawerRow::TogglePhysicalKeyboard => {
                self.set_physical_keyboard(!self.physical_keyboard, cx);
                true
            }
            DrawerRow::SaveClip => {
                irori_ui::backend(cx).save_clip();
                self.set_status(t("bigpicture.overlay.drawer.clip_saved"), false, cx);
                true
            }
            DrawerRow::MarkMoment => {
                crate::overlay::mark_moment(self.game_id.clone(), cx);
                self.set_status(t("bigpicture.overlay.drawer.moment_saved"), false, cx);
                true
            }
            DrawerRow::TakeScreenshot => {
                irori_ui::backend(cx)
                    .hw
                    .take_screenshot(Some(self.game_id.clone()));
                self.set_status(t("bigpicture.overlay.drawer.screenshot_saved"), false, cx);
                true
            }
            DrawerRow::StopGame => {
                self.ask_end(false, cx);
                true
            }
            DrawerRow::CancelEnd => {
                self.go_back(cx);
                true
            }
            DrawerRow::ConfirmEnd => {
                self.confirm_end(cx);
                true
            }
            DrawerRow::PromoteHome => {
                (self.on_promote_bp)(PendingBpDest::Home, cx);
                true
            }
            DrawerRow::PromoteLibrary => {
                (self.on_promote_bp)(PendingBpDest::Library, cx);
                true
            }
            DrawerRow::PromoteMods => {
                (self.on_promote_bp)(PendingBpDest::Mods, cx);
                true
            }
            _ => false,
        }
    }

    pub(super) fn refresh_achievements(&mut self, cx: &mut Context<Self>) {
        let id = self.game_id.clone();
        let b = irori_ui::backend(cx);
        let lang = b.settings.app().ui_language.clone();
        self.achievement_interest
            .get_or_insert_with(|| b.watch_achievement_progress(&id));
        let revision = irori_ui::models(cx)
            .library
            .read(cx)
            .achievement_revision(&id);
        let changed = self.achievement_revision != revision;
        self.achievement_revision = revision;
        if changed && let Some(list) = b.published_achievements(&id, &lang) {
            self.achievements = list;
            self.achievements_loaded = true;
            cx.notify();
            return;
        }
        let task =
            irori_ui::state::run_infallible(
                cx,
                async move { b.achievements(&id, &lang).await.ok() },
            );
        cx.spawn(async move |this, cx| {
            if let Some(list) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    if revision != this.achievement_revision {
                        return;
                    }
                    if let Some(list) = list {
                        this.achievements = list;
                    }
                    this.achievements_loaded = true;
                    cx.notify();
                })
            {
                tracing::debug!(?err, "overlay drawer closed before achievements loaded");
            }
        })
        .detach();
    }

    pub(super) fn refresh_notes(&mut self, cx: &App) {
        let snap = irori_ui::backend(cx).userdata.snapshot();
        let mut all = Vec::new();
        if let Some(days) = snap.journal.get(&self.game_id.key()) {
            for (day, entries) in days.iter().rev() {
                for entry in entries.iter().rev() {
                    all.push((*day, entry.clone()));
                }
            }
        }
        self.notes = all;
    }

    pub(super) fn refresh_captures(&mut self, cx: &App) {
        let key = self.game_id.key();
        let index = irori_ui::backend(cx).screenshots();
        self.captures = index.for_game(&key).take(24).cloned().collect();
    }

    pub(super) fn render_achievements_body(&self, c: Colors) -> AnyElement {
        if !self.achievements_loaded {
            return bp_muted_xs(t("bigpicture.overlay.drawer.loading"), c).into_any_element();
        }
        if self.achievements.is_empty() {
            return bp_muted_xs(t("bigpicture.overlay.drawer.no_achievements"), c)
                .into_any_element();
        }
        let unlocked = self.achievements.iter().filter(|a| a.is_unlocked()).count();
        let total = self.achievements.len();
        let summary = if irori_core::Achievement::partial_list(&self.achievements) {
            t_args(
                "bigpicture.ach.filter_unlocked",
                &[("count", &unlocked.to_string())],
            )
        } else {
            t_args(
                "bigpicture.overlay.achievements_progress",
                &[
                    ("unlocked", unlocked.to_string().as_str()),
                    ("total", total.to_string().as_str()),
                ],
            )
        };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(bp_muted_xs(summary, c).font_semibold()),
            )
            .children(self.achievements.iter().take(20).map(|ach| {
                let unlocked = ach.is_unlocked();
                bp_h_box(
                    0.6,
                    c.foreground.opacity(if unlocked { 0.08 } else { 0.03 }),
                    c.foreground.opacity(0.08),
                )
                .p_2p5()
                .gap_2p5()
                .items_center()
                .child(
                    Icon::new(if unlocked {
                        IconName::Trophy
                    } else {
                        IconName::Lock
                    })
                    .small()
                    .text_color(if unlocked {
                        c.primary
                    } else {
                        c.muted_foreground
                    }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .text_color(if unlocked {
                                    c.foreground
                                } else {
                                    c.muted_foreground
                                })
                                .child(ach.name.clone()),
                        )
                        .when(!ach.description.is_empty(), |d| {
                            d.child(bp_muted_xs(ach.description.clone().into(), c).truncate())
                        }),
                )
            }))
            .into_any_element()
    }

    pub(super) fn render_notes_list(&self, c: Colors) -> AnyElement {
        if self.notes.is_empty() {
            return bp_muted_xs(t("bigpicture.overlay.drawer.no_notes"), c).into_any_element();
        }
        v_flex()
            .gap_2()
            .children(self.notes.iter().take(12).map(|(day, note)| {
                bp_v_box(0.6, c.foreground.opacity(0.05), c.foreground.opacity(0.08))
                    .p_2p5()
                    .gap_1()
                    .child(bp_muted_xs(day.to_string().into(), c))
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.foreground)
                            .child(note.text.clone()),
                    )
            }))
            .into_any_element()
    }

    pub(super) fn render_captures_list(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        if self.captures.is_empty() {
            return bp_muted_xs(t("bigpicture.overlay.drawer.no_captures"), c).into_any_element();
        }
        v_flex()
            .gap_1p5()
            .children(self.captures.iter().take(12).map(|shot| {
                let name = shot
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let is_video = irori_services::screenshots::is_video(&shot.path);
                let thumb = (!is_video)
                    .then(|| irori_ui::components::art_img_path(&shot.path, 160, false, cx))
                    .flatten();
                let preview = bp_art_box(
                    thumb,
                    if is_video {
                        IconName::Video
                    } else {
                        IconName::Image
                    },
                    c.primary,
                    c.foreground.opacity(0.08),
                    rems(0.35),
                )
                .w(rems(4.0))
                .h(rems(2.25))
                .flex_shrink_0();
                bp_h_box(0.55, c.foreground.opacity(0.05), c.foreground.opacity(0.08))
                    .px_2()
                    .py_1p5()
                    .gap_2p5()
                    .items_center()
                    .child(preview)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .truncate()
                            .text_color(c.foreground)
                            .child(name),
                    )
                    .when(is_video, |d| {
                        d.child(bp_chip(
                            t("bigpicture.overlay.drawer.video_clip"),
                            c.primary.opacity(0.16),
                            c.primary,
                        ))
                    })
            }))
            .into_any_element()
    }

    pub(super) fn render_keyboard_pane(
        &self,
        purpose: OskPurpose,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let preview = if self.osk_text.is_empty() {
            t(match purpose {
                OskPurpose::QuickText => "bigpicture.overlay.drawer.keyboard_placeholder",
                OskPurpose::NewNote => "bigpicture.overlay.drawer.note_placeholder",
            })
        } else {
            SharedString::from(self.osk_text.clone())
        };
        let layer_badge = match self.osk.layer {
            OskLayer::Alpha => "abc",
            OskLayer::Upper => "ABC",
            OskLayer::Symbols => "123",
            OskLayer::Accents => "áéí",
        };
        let rows = self.osk.rows();
        v_flex()
            .gap_2p5()
            .child(
                bp_h_box(
                    0.65,
                    c.foreground.opacity(0.07),
                    if self.physical_keyboard {
                        c.primary
                    } else {
                        c.foreground.opacity(0.14)
                    },
                )
                .id("overlay-osk-input-box")
                .cursor_pointer()
                .px_3()
                .py_2p5()
                .justify_between()
                .items_center()
                .gap_2()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_physical_keyboard(!this.physical_keyboard, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(if self.osk_text.is_empty() {
                            c.muted_foreground
                        } else {
                            c.foreground
                        })
                        .truncate()
                        .child(preview),
                )
                .child(bp_chip(
                    layer_badge.into(),
                    c.foreground.opacity(0.08),
                    c.muted_foreground,
                )),
            )
            .child(
                v_flex()
                    .gap_1()
                    .children(rows.iter().enumerate().map(|(r_ix, keys)| {
                        h_flex()
                            .w_full()
                            .gap_1()
                            .children(keys.iter().enumerate().map(|(c_ix, &key)| {
                                let focused = self.osk.row == r_ix && self.osk.col == c_ix;
                                let label = osk_key_label(key, self.osk.layout, self.osk.layer);
                                let base = h_flex()
                                    .id(("overlay-osk-key", r_ix * 16 + c_ix))
                                    .when(r_ix == 0 && c_ix == 0, |d| {
                                        d.debug_selector(|| "overlay-osk-first".into())
                                    })
                                    .when(key == OskKey::Done, |d| {
                                        d.debug_selector(|| "overlay-osk-done".into())
                                    })
                                    .flex_1()
                                    .h(rems(2.25))
                                    .justify_center()
                                    .items_center()
                                    .rounded(rems(0.45))
                                    .border_1()
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_semibold();
                                bp_selectable_style(base, focused, false, c)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.osk.row = r_ix;
                                        this.osk.col = c_ix;
                                        let out = this.osk.activate_key(key, &mut this.osk_text);
                                        if out == OskOutcome::CloseToGrid {
                                            this.close_keyboard(true, cx);
                                        } else {
                                            cx.notify();
                                        }
                                    }))
                                    .child(label)
                            }))
                    })),
            )
            .child(bp_muted_xs(
                if self.physical_keyboard {
                    t("bigpicture.overlay.drawer.physical_kb_on")
                } else {
                    t("bigpicture.overlay.drawer.physical_kb_hint")
                },
                c,
            ))
            .into_any_element()
    }
}

fn osk_key_label(
    key: OskKey,
    layout: irori_ui_bigpicture::osk::OskLayout,
    layer: OskLayer,
) -> SharedString {
    match key {
        OskKey::Char(ch) => {
            if layer == OskLayer::Alpha {
                SharedString::from(ch.to_lowercase())
            } else {
                SharedString::new_static(ch)
            }
        }
        OskKey::Shift => SharedString::new_static("⇧"),
        OskKey::Backspace => SharedString::new_static("⌫"),
        OskKey::Space => SharedString::new_static("␣"),
        OskKey::Clear => SharedString::new_static("CLR"),
        OskKey::CycleLayout => SharedString::new_static(layout.label()),
        OskKey::ToggleLayer => SharedString::new_static("123"),
        OskKey::Done => SharedString::new_static("✓"),
        OskKey::Enter => SharedString::new_static("↵"),
        OskKey::Escape => SharedString::new_static("Esc"),
    }
}
