//! Steam launch preview and header controls shared by game settings and the command picker.
use std::collections::BTreeSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use irori_core::GameId;
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchScope, merge_into_steam_line,
};
use irori_ui::components::{CAPSULE_RADIUS, StoreLogo};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use super::steam_launch_bar::{
    OnSteamSaved, compose_for_ui_with_extras, flush_sidecars, save_to_steam_with_compat,
    steam_copy_button, steam_sync_status_label,
};

/// The line shared by preview, copy and save. Plain Steam edits must not
/// remove wrappers that Irori normally manages, such as gamescope.
pub struct SteamPreview {
    pub saved: Option<String>,
    pub comp: SteamLaunchComposition,
    pub merged: Option<String>,
}

impl SteamPreview {
    pub fn new(
        current: Option<&str>,
        draft: Option<&str>,
        managed_changed: bool,
        extras: &SteamGameLaunchExtras,
        compose: impl FnOnce() -> SteamLaunchComposition,
    ) -> Self {
        let saved = current
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let (comp, merged) = if let Some(line) = draft
            && saved.is_some()
            && !managed_changed
        {
            (
                SteamLaunchComposition::default(),
                (!line.is_empty()).then(|| line.to_owned()),
            )
        } else {
            let comp = compose();
            let merged = merge_into_steam_line(draft.or(saved.as_deref()), &comp, extras);
            (comp, merged)
        };
        Self {
            saved,
            comp,
            merged,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SteamLoadState {
    #[default]
    Loading,
    Ready(Option<String>),
    Unavailable,
}

#[derive(Debug, Clone, Default)]
pub struct SteamSyncState {
    pub extras: SteamGameLaunchExtras,
    pub load: SteamLoadState,
    /// Tracks active DLL overrides seen during this session so uninstalling
    /// ReShade, OptiScaler, or a mod also strips its DLL from `WINEDLLOVERRIDES`.
    seen_dll_overrides: BTreeSet<String>,
}

impl SteamSyncState {
    fn saved_line(&self) -> Option<&str> {
        match &self.load {
            SteamLoadState::Ready(line) => line.as_deref(),
            _ => None,
        }
    }

    pub fn update_extras(&mut self, mut next: SteamGameLaunchExtras) {
        let active: BTreeSet<String> = next
            .active_dll_overrides
            .iter()
            .map(|d| d.to_ascii_lowercase())
            .collect();
        self.seen_dll_overrides.extend(active.iter().cloned());
        for prev in &self.seen_dll_overrides {
            if !active.contains(prev)
                && !next
                    .inactive_dll_overrides
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(prev))
            {
                next.inactive_dll_overrides.push(prev.clone());
            }
        }
        self.extras = next;
    }
}

pub struct SteamControlData {
    comp: SteamLaunchComposition,
    merged: Option<String>,
    is_ready: bool,
    launch_dirty: bool,
    proton_pending: Option<Option<String>>,
    status_label: SharedString,
    copy_cmd: Option<String>,
}

impl SteamControlData {
    pub fn new(
        id: &GameId,
        sync: &SteamSyncState,
        draft: Option<&str>,
        managed: bool,
        proton_pending: Option<Option<String>>,
        cx: &App,
    ) -> Option<Self> {
        let scope = SteamLaunchScope::PerGame(id.clone());
        let extras = &sync.extras;
        let saved = sync.saved_line();
        let preview = SteamPreview::new(saved, draft, managed, extras, || {
            compose_for_ui_with_extras(&scope, extras, cx)
        });
        let is_ready = matches!(sync.load, SteamLoadState::Ready(_));
        let launch_dirty = is_ready && preview.merged != preview.saved;
        let dirty = launch_dirty || proton_pending.is_some();
        if preview.comp.command.is_none() && !dirty {
            return None;
        }
        let status_label = steam_sync_status_label(
            launch_dirty,
            preview.comp.features.len(),
            preview.merged.is_some(),
            proton_pending.is_some(),
            is_ready && !dirty,
        );
        let copy_cmd = preview.merged.clone().filter(|_| is_ready);
        Some(SteamControlData {
            comp: preview.comp,
            merged: preview.merged,
            is_ready,
            launch_dirty,
            proton_pending,
            status_label,
            copy_cmd,
        })
    }

    pub fn save_launch(&self) -> bool {
        self.launch_dirty || (!self.is_ready && self.merged.is_some())
    }

    fn save_button(&self, id: &GameId, on_saved: OnSteamSaved) -> Option<Button> {
        let save_launch = self.save_launch();
        let proton_pending = self.proton_pending.clone();
        if !(save_launch || proton_pending.is_some()) {
            return None;
        }
        let (comp, id_save, target_line) = (self.comp.clone(), id.clone(), self.merged.clone());
        let label = t(
            if !save_launch || target_line.is_some() || proton_pending.is_some() {
                "settings.steam_bar.save_to_steam"
            } else {
                "settings.steam_bar.clear_irori"
            },
        );
        let btn = Button::new("header-steam-save")
            .primary()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Check)
            .label(label)
            .on_click(move |_, window, cx| {
                if save_launch {
                    flush_sidecars(&comp, &SteamLaunchScope::PerGame(id_save.clone()), cx);
                }
                save_to_steam_with_compat(
                    id_save.clone(),
                    save_launch,
                    target_line.clone(),
                    proton_pending.clone(),
                    Some(on_saved.clone()),
                    window,
                    cx,
                );
            });
        Some(btn)
    }

    pub fn render(
        &self,
        id: &GameId,
        open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_saved: OnSteamSaved,
        cx: &App,
    ) -> AnyElement {
        let dirty = self.launch_dirty || self.proton_pending.is_some();
        let c = UiColors::of(cx);
        let dot_color = dirty
            .then_some(c.warning)
            .or_else(|| (self.is_ready && !dirty).then_some(c.success));
        let open_tip = t("settings.steam_bar.open_launch_tip");
        let status_pill = h_flex()
            .items_center()
            .gap_1()
            .pl_2p5()
            .pr_1()
            .py_0p5()
            .rounded_full()
            .bg(if dirty {
                c.warning.opacity(0.12)
            } else {
                c.bg.opacity(0.55)
            })
            .border_1()
            .border_color(if dirty {
                c.warning.opacity(0.45)
            } else {
                c.hairline
            })
            .child(
                h_flex()
                    .id("header-steam-open")
                    .items_center()
                    .gap_1p5()
                    .py_0p5()
                    .px_1()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(c.secondary.opacity(0.65)))
                    .tooltip(move |window, cx| {
                        irori_ui::tooltip::plain(open_tip.clone(), window, cx)
                    })
                    .on_click(open)
                    .child(
                        StoreLogo::Steam
                            .icon()
                            .small()
                            .text_color(if dirty { c.warning } else { c.muted })
                            .flex_shrink_0(),
                    )
                    .when_some(dot_color, |row, color| {
                        row.child(div().size(px(7.)).rounded_full().flex_shrink_0().bg(color))
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .whitespace_nowrap()
                            .text_color(if dirty { c.fg } else { c.muted })
                            .child(self.status_label.clone()),
                    ),
            )
            .children(self.copy_cmd.clone().map(|cmd| {
                steam_copy_button(
                    "header-steam-copy",
                    cmd,
                    self.comp.clone(),
                    SteamLaunchScope::PerGame(id.clone()),
                )
            }));

        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(status_pill)
            .children(self.save_button(id, on_saved))
            .into_any_element()
    }
}
