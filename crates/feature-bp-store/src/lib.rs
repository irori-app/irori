//! Big Picture Mod Store, Media & Activity hub, and Settings/Prefix Transfer
//! sheet (`irori-bp-store`).
//!
//! Optional satellite crate mounted by `BigPictureView` via
//! `irori_ui_bigpicture::hooks::BpHooks` under the `feature-bp-store` feature.
//! Mod Store support is further gated under `feature-mods`.

#![forbid(unsafe_code)]

#[doc(hidden)]
pub mod media_activity;
#[cfg(feature = "feature-mods")]
#[doc(hidden)]
pub mod mod_store;
#[cfg(feature = "feature-mods")]
#[doc(hidden)]
pub mod mod_store_detail;
#[doc(hidden)]
pub mod transfer_sheet;

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, rems,
};
use irori_core::GameId;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::hooks::{BpHost, BpStoreController, register_hooks};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::osk::{OskKey, OskOutcome, OskState};
use irori_ui_bigpicture::osk_deck::{OskDeckProps, render_osk_deck};
use irori_ui_bigpicture::row_helpers::bp_selectable_style;
use irori_ui_bigpicture::types::{
    FilePickerMode, FilePickerTarget, Hint, Overlay, game_title_or_id,
};

/// Stateful GPUI entity owning Big Picture's Mod Store, Media & Activity hub,
/// and Settings/Prefix Transfer sheet.
pub struct BpStoreView {
    pub(crate) host: BpHost,
    #[cfg(feature = "feature-mods")]
    #[doc(hidden)]
    pub mod_store: Option<mod_store::ModStoreState>,
    #[cfg(feature = "feature-mods")]
    #[doc(hidden)]
    pub last_mod_store_game: Option<GameId>,
    #[doc(hidden)]
    pub media_activity: Option<media_activity::MediaActivityState>,
    #[doc(hidden)]
    pub transfer_sheet: Option<transfer_sheet::TransferSheetState>,
    pub(crate) transfer_task: Option<Task<()>>,
    pub(crate) transfer_scroll: ScrollHandle,
}

impl BpStoreView {
    pub fn new(host: BpHost) -> Self {
        Self {
            host,
            #[cfg(feature = "feature-mods")]
            mod_store: None,
            #[cfg(feature = "feature-mods")]
            last_mod_store_game: None,
            media_activity: None,
            transfer_sheet: None,
            transfer_task: None,
            transfer_scroll: ScrollHandle::new(),
        }
    }

    pub(crate) fn emit_cue(&self, cue: Cue, cx: &mut Context<Self>) {
        self.host.emit_cue(cue, cx);
    }

    pub(crate) fn set_overlay(&self, overlay: Option<Overlay>, cx: &mut Context<Self>) {
        self.host.set_overlay(overlay, cx);
    }

    pub(crate) fn refocus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.host.refocus(window, cx);
    }

    pub(crate) fn is_overlay_transfer_sheet(&self, cx: &App) -> bool {
        matches!(self.host.current_overlay(cx), Some(Overlay::TransferSheet))
    }

    pub(crate) fn simple_row(
        id: SharedString,
        icon: IconName,
        label: SharedString,
        focused: bool,
        c: Colors,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Self::overlay_row(id, icon, label, (focused, false, false), c, on_click, cx)
    }

    pub(crate) fn overlay_row(
        id: SharedString,
        icon: IconName,
        label: SharedString,
        (focused, danger, loading): (bool, bool, bool),
        c: Colors,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        bp_selectable_style(
            h_flex()
                .id(id)
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .aria_selected(focused)
                .when(focused, |d| d.aria_active_descendant())
                .w_full()
                .h(rems(2.9))
                .px_4()
                .gap_3p5()
                .items_center()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .text_base(),
            focused,
            danger,
            c,
        )
        .child(Icon::new(icon))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when(loading, |d| d.child(Spinner::new()))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
            this.refocus(window, cx);
        }))
        .into_any_element()
    }

    pub(crate) fn game_title_or_id(&self, id: &GameId, cx: &App) -> String {
        game_title_or_id(id, cx)
    }

    pub(crate) fn open_file_picker_with_mode(
        &self,
        title: SharedString,
        start: PathBuf,
        target: FilePickerTarget,
        mode: FilePickerMode,
        cx: &mut Context<Self>,
    ) {
        let initial = (!start.as_os_str().is_empty()).then_some(start);
        self.host.open_file_picker(target, mode, initial, title, cx);
    }

    pub(crate) fn metrics(&self, window: &Window) -> Metrics {
        let size = irori_ui::style::visible_size(window);
        let rem = f32::from(window.rem_size()).max(1.0);
        Metrics::styled(
            f32::from(size.width) / rem,
            f32::from(size.height) / rem,
            irori_ui_bigpicture::theme::CoverStyle::default(),
        )
    }

    fn active_osk_info(&self, cx: &App) -> Option<(OskState, String, Option<usize>, SharedString)> {
        if let Some(st) = self.media_activity.as_ref()
            && let Some(osk) = st.osk
        {
            return Some((
                osk,
                st.media_query.clone(),
                Some(self.media_activity_item_count(cx)),
                t("bigpicture.mods.filter_games"),
            ));
        }
        #[cfg(feature = "feature-mods")]
        if let Some(ms) = self.mod_store.as_ref()
            && let Some(osk) = ms.osk
        {
            let (query, count, ph) = if ms.focus == mod_store::ModStoreFocus::Games {
                (
                    ms.game_query.clone(),
                    Some(ms.filtered_game_indices().len()),
                    t("bigpicture.mods.filter_games"),
                )
            } else {
                (
                    ms.query.clone(),
                    None,
                    t("bigpicture.mods.search_placeholder"),
                )
            };
            return Some((osk, query, count, ph));
        }
        None
    }

    pub(crate) fn osk_input(
        &mut self,
        input: GamepadInput,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_osk_action(|osk, q| osk.handle_input(input, q), cx);
    }

    fn run_osk_action(
        &mut self,
        act: impl FnOnce(&mut OskState, &mut String) -> OskOutcome,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(st) = self.media_activity.as_mut()
            && let Some(mut osk) = st.osk
        {
            let prev_len = st.media_query.chars().count();
            let outcome = act(&mut osk, &mut st.media_query);
            st.osk = Some(osk);
            match outcome {
                OskOutcome::QueryChanged => {
                    let next_len = st.media_query.chars().count();
                    st.ix = 0;
                    st.scroll.scroll_to_item(0);
                    self.emit_cue(
                        if next_len < prev_len {
                            Cue::KeyboardBackspace
                        } else {
                            Cue::KeyboardKey
                        },
                        cx,
                    );
                }
                OskOutcome::CloseToGrid => {
                    st.osk = None;
                    st.ix = 0;
                    st.scroll.scroll_to_item(0);
                    self.emit_cue(Cue::MenuClose, cx);
                }
                OskOutcome::LayerChanged => self.emit_cue(Cue::Toggle, cx),
                OskOutcome::Moved | OskOutcome::SpecialKey(_) | OskOutcome::None => {}
            }
            cx.notify();
            self.host.notify(cx);
            return true;
        }
        #[cfg(feature = "feature-mods")]
        if let Some(ms) = self.mod_store.as_mut()
            && let Some(mut osk) = ms.osk
        {
            let is_games = ms.focus == mod_store::ModStoreFocus::Games;
            let (prev_len, outcome, next_len) = if is_games {
                let prev = ms.game_query.chars().count();
                let out = act(&mut osk, &mut ms.game_query);
                let next = ms.game_query.chars().count();
                (prev, out, next)
            } else {
                let prev = ms.query.chars().count();
                let out = act(&mut osk, &mut ms.query);
                let next = ms.query.chars().count();
                (prev, out, next)
            };
            ms.osk = Some(osk);
            let mut should_reload = false;
            match outcome {
                OskOutcome::QueryChanged => {
                    if is_games {
                        ms.game_ix = 0;
                        ms.games_scroll.scroll_to_item(0);
                    }
                    self.emit_cue(
                        if next_len < prev_len {
                            Cue::KeyboardBackspace
                        } else {
                            Cue::KeyboardKey
                        },
                        cx,
                    );
                }
                OskOutcome::CloseToGrid => {
                    ms.osk = None;
                    if is_games {
                        let visible = ms.filtered_game_indices().len();
                        ms.game_ix = ms.game_ix.min(visible.saturating_sub(1));
                    }
                    should_reload = true;
                    self.emit_cue(Cue::MenuClose, cx);
                }
                OskOutcome::LayerChanged => self.emit_cue(Cue::Toggle, cx),
                OskOutcome::Moved | OskOutcome::SpecialKey(_) | OskOutcome::None => {}
            }
            if should_reload {
                self.reload_mod_store(cx);
            }
            cx.notify();
            self.host.notify(cx);
            return true;
        }
        false
    }

    pub(crate) fn render_osk(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (osk, query, matches, placeholder) = self.active_osk_info(cx)?;
        let weak = cx.weak_entity();
        let on_key = Rc::new(
            move |ri: usize, ci: usize, key: OskKey, window: &mut Window, cx: &mut App| {
                if let Err(err) = weak.update(cx, |this, cx| {
                    let ran = this.run_osk_action(
                        |osk, q| {
                            osk.row = ri;
                            osk.col = ci;
                            osk.activate_key(key, q)
                        },
                        cx,
                    );
                    if ran {
                        this.refocus(window, cx);
                    }
                }) {
                    tracing::debug!(?err, "bp-store osk key click after view drop");
                }
            },
        );
        Some(render_osk_deck(
            OskDeckProps {
                osk,
                query,
                placeholder,
                matches,
                is_filename: false,
                recent_strip: None,
                on_key,
            },
            c,
            m,
            cx,
        ))
    }

    fn on_file_picker_result(
        &mut self,
        target: FilePickerTarget,
        chosen: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match target {
            FilePickerTarget::ExportGameSettings(id) => {
                self.set_overlay(None, cx);
                self.run_bp_export_settings(id, chosen, window, cx);
                true
            }
            FilePickerTarget::ImportGameSettings(id) => {
                self.set_overlay(None, cx);
                self.run_bp_import_settings_file(id, chosen, window, cx);
                true
            }
            FilePickerTarget::BackupPrefix {
                prefix,
                skip_install_dirs,
                skip_caches,
                stop_running,
            } => {
                self.transfer_sheet = None;
                self.set_overlay(None, cx);
                self.run_bp_start_prefix_backup(
                    irori_services_backups::PrefixBackupRequest {
                        prefix,
                        dest_archive: chosen,
                        options: irori_services_backups::PrefixBackupOptions {
                            skip_install_dirs,
                            skip_caches,
                            ..Default::default()
                        },
                        stop_running,
                    },
                    window,
                    cx,
                );
                true
            }
            FilePickerTarget::RestorePrefixArchive(id) => {
                self.open_bp_restore_prefix_preview(id, chosen, None, window, cx);
                true
            }
            FilePickerTarget::RestorePrefixDest { id, archive } => {
                self.update_bp_restore_prefix_dest(id, archive, chosen, window, cx);
                true
            }
            _ => false,
        }
    }

    fn hints(&self, overlay: &Overlay) -> Option<Vec<Hint>> {
        use GamepadInput::*;
        let one = |input: GamepadInput, key: &str| (vec![input], t(key));
        let pair = |a: GamepadInput, b: GamepadInput, key: &str| (vec![a, b], t(key));
        let select = || one(Confirm, "bigpicture.hint.select");
        let back = || one(Back, "bigpicture.hint.back");
        let close = || one(Back, "bigpicture.hint.close");
        let switch_tab = || pair(PrevPage, NextPage, "bigpicture.hint.switch_tab");

        match overlay {
            Overlay::TransferSheet => Some(vec![select(), close()]),
            #[cfg(feature = "feature-mods")]
            Overlay::ModStore => Some(match self.mod_store.as_ref() {
                None => vec![close()],
                Some(ms)
                    if ms.detail.is_some() || ms.confirm_remove.is_some() || ms.sheet.is_some() =>
                {
                    vec![select(), back()]
                }
                Some(ms) if matches!(ms.focus, mod_store::ModStoreFocus::InstalledBar(_)) => {
                    vec![select(), switch_tab(), back()]
                }
                Some(ms) if ms.focus == mod_store::ModStoreFocus::Games => vec![
                    one(Confirm, "bigpicture.mods.browse_mods"),
                    one(Search, "bigpicture.mods.filter_games"),
                    switch_tab(),
                    close(),
                ],
                Some(ms) => {
                    let (confirm_key, alt_key) = if ms.tab == mod_store::ModSourceTab::Installed {
                        ("bigpicture.mods.toggle_hint", "bigpicture.mods.remove")
                    } else if ms.tab == mod_store::ModSourceTab::Collections {
                        ("bigpicture.hint.details", "bigpicture.mods.tab.collections")
                    } else {
                        ("bigpicture.hint.details", "bigpicture.action.install")
                    };
                    let back_hint = if ms.opened_from_menu {
                        one(Back, "bigpicture.mods.change_game")
                    } else {
                        close()
                    };
                    vec![
                        one(Confirm, confirm_key),
                        one(Alt, alt_key),
                        one(Search, "bigpicture.hint.search"),
                        switch_tab(),
                        back_hint,
                    ]
                }
            }),
            #[cfg(not(feature = "feature-mods"))]
            Overlay::ModStore => Some(vec![close()]),
            Overlay::MediaActivity => Some(match self.media_activity.as_ref() {
                None => vec![close()],
                Some(st) if st.lightbox.is_some() => vec![
                    pair(Left, Right, "bigpicture.activity.hint.step"),
                    one(Alt, "bigpicture.activity.open_game"),
                    back(),
                ],
                Some(st) if st.note_reader.is_some() => {
                    vec![one(Confirm, "bigpicture.activity.open_game"), back()]
                }
                Some(st) => {
                    let mut out = match st.tab {
                        media_activity::MediaActivityTab::Activity => vec![
                            one(Confirm, "bigpicture.activity.open_game"),
                            one(Alt, "bigpicture.activity.hint.period"),
                            one(Search, "bigpicture.activity.hint.filter"),
                        ],
                        media_activity::MediaActivityTab::Media => vec![
                            one(Confirm, "bigpicture.activity.hint.view"),
                            one(Alt, "bigpicture.activity.hint.filter"),
                            one(Search, "bigpicture.mods.filter_games"),
                        ],
                        media_activity::MediaActivityTab::Achievements => {
                            vec![one(Confirm, "bigpicture.activity.open_game")]
                        }
                        media_activity::MediaActivityTab::JournalBacklog => {
                            vec![select(), one(Alt, "bigpicture.activity.hint.filter")]
                        }
                    };
                    out.extend([switch_tab(), close()]);
                    out
                }
            }),
            _ => None,
        }
    }
}

struct BpStoreHandle(Entity<BpStoreView>);

/// Downcast a mounted [`BpStoreController`] back to its [`BpStoreView`] entity.
#[doc(hidden)]
pub fn entity(ctrl: &dyn BpStoreController) -> Option<Entity<BpStoreView>> {
    ctrl.as_any()
        .downcast_ref::<BpStoreHandle>()
        .map(|h| h.0.clone())
}

impl BpStoreController for BpStoreHandle {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn supports_mod_store(&self) -> bool {
        cfg!(feature = "feature-mods")
    }

    #[cfg(feature = "feature-mods")]
    fn open_mod_store(&self, game_id: Option<GameId>, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.open_mod_store(game_id, cx));
    }

    #[cfg(not(feature = "feature-mods"))]
    fn open_mod_store(&self, _game_id: Option<GameId>, _cx: &mut App) {}

    #[cfg(feature = "feature-mods")]
    fn mod_store_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.mod_store_input(input, window, cx));
    }

    #[cfg(not(feature = "feature-mods"))]
    fn mod_store_input(&self, _input: GamepadInput, _window: &mut Window, _cx: &mut App) {}

    #[cfg(feature = "feature-mods")]
    fn render_mod_store(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |this, cx| this.render_mod_store(c, m, cx))
    }

    #[cfg(not(feature = "feature-mods"))]
    fn render_mod_store(&self, _c: Colors, _m: Metrics, _cx: &mut App) -> AnyElement {
        div().into_any_element()
    }

    fn open_media_activity(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| this.open_media_activity(cx));
    }

    fn open_media_gallery(&self, cx: &mut App) {
        self.0.update(cx, |this, cx| {
            this.open_media_activity(cx);
            if let Some(state) = this.media_activity.as_mut() {
                state.tab = media_activity::MediaActivityTab::Media;
            }
        });
    }

    fn media_activity_input(
        &self,
        input: GamepadInput,
        _compact: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |this, cx| this.media_activity_input(input, window, cx));
    }

    fn render_media_activity(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |this, cx| this.render_media_activity(c, m, cx))
    }

    fn open_copy_settings(&self, id: GameId, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.open_bp_copy_settings(id, window, cx));
    }

    fn open_export_settings(&self, id: GameId, _window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.open_bp_export_settings(id, cx));
    }

    fn open_import_settings(&self, id: GameId, _window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.open_bp_import_settings(id, cx));
    }

    fn open_prefix_backup(&self, id: GameId, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.open_bp_backup_prefix(id, window, cx));
    }

    fn open_prefix_restore(&self, id: GameId, _window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.open_bp_restore_prefix_picker(id, cx));
    }

    fn on_file_picker_result(
        &self,
        target: FilePickerTarget,
        path: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.0.update(cx, |this, cx| {
            this.on_file_picker_result(target, path, window, cx)
        })
    }

    fn transfer_sheet_ix(&self, cx: &App) -> Option<usize> {
        self.0.read(cx).transfer_sheet.as_ref().map(|s| s.ix())
    }

    fn is_transfer_open(&self, cx: &App) -> bool {
        self.0.read(cx).transfer_sheet.is_some()
    }

    fn clear_transfer_sheet(&self, cx: &mut App) {
        self.0.update(cx, |this, _| {
            this.transfer_sheet = None;
            this.transfer_task = None;
        });
    }

    fn transfer_sheet_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |this, cx| this.transfer_sheet_input(input, window, cx));
    }

    fn render_transfer_sheet(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |this, cx| this.render_transfer_sheet(c, m, cx))
    }

    fn hints(&self, overlay: &Overlay, cx: &App) -> Option<Vec<Hint>> {
        self.0.read(cx).hints(overlay)
    }
}

/// Register the [`BpStoreView`] factory with `irori_ui_bigpicture::hooks`.
pub fn init(cx: &mut App) {
    irori_ui_bigpicture::register_catalogs();
    register_hooks(
        |hooks| {
            hooks.store = Some(Rc::new(|host, _window, cx| {
                let entity = cx.new(|_| BpStoreView::new(host));
                Box::new(BpStoreHandle(entity))
            }));
        },
        cx,
    );
}
