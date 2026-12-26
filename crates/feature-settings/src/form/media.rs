//! Media settings use the existing registry controls, credentials and download jobs.
mod library;
mod priority;

use std::{cell::Cell, rc::Rc};

use super::{SettingsForm, control_helpers::viewport_rem};
use crate::{
    launchbox::LaunchBoxPanel, registry::FieldSpec, screenscraper::ScreenScraperPanel,
    widgets::group_panel,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services::screenscraper::RomMedia as _;
use irori_ui::{
    backend,
    components::{CapsuleBtn, CapsuleBtnExt as _, CapsuleTab, CapsuleTabs, layout::grid_columns},
    i18n::{t, t_args},
    models,
    style::{KeyboardFocusable as _, TEXT_CONTRAST, legible},
    surface::{hairline, icon_halo},
    theme::UiColors,
};

#[derive(Default)]
pub(super) struct MediaPage {
    provider: Option<Provider>,
    display: bool,
    priority: bool,
    offer: bool,
    saving: bool,
    scroll: ScrollHandle,
    reveal: Rc<Cell<Option<&'static str>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provider {
    Roms,
    Grid,
    Igdb,
    Local,
}

impl Provider {
    const ALL: [Self; 4] = [Self::Roms, Self::Grid, Self::Igdb, Self::Local];

    fn name(self) -> &'static str {
        match self {
            Self::Roms => "ScreenScraper",
            Self::Grid => "SteamGridDB",
            Self::Igdb => "IGDB",
            Self::Local => "LaunchBox",
        }
    }

    fn field(self) -> &'static str {
        match self {
            Self::Roms => "panel.screenscraper",
            Self::Grid => "steamGridDbApiKey",
            Self::Igdb => "panel.igdb",
            Self::Local => "iroriLaunchBox",
        }
    }

    fn contains(self, path: &str) -> bool {
        self.field() == path
            || matches!(
                (self, path),
                (Self::Igdb, "iroriIgdb") | (Self::Local, "panel.launchbox")
            )
    }

    fn card(self, cx: &Context<SettingsForm>) -> (&'static str, SharedString, IconName, Hsla) {
        let theme = cx.theme();
        match self {
            Self::Roms => (
                "media-roms",
                t("settings.media.roms"),
                IconName::Gamepad2,
                theme.magenta,
            ),
            Self::Grid => (
                "media-grid",
                t("settings.media.grid"),
                IconName::Image,
                theme.blue,
            ),
            Self::Igdb => (
                "media-igdb",
                t("settings.media.igdb"),
                IconName::LibraryBig,
                theme.primary,
            ),
            Self::Local => (
                "media-local",
                t("settings.media.local"),
                IconName::DatabaseBackup,
                theme.success,
            ),
        }
    }
}

pub(super) const PROVIDERS: [&str; 5] = [
    "iroriGameDb",
    "iroriLutris",
    "iroriWikipedia",
    "iroriIgdb",
    "iroriVndb",
];

fn source_path(key: &str) -> Option<&'static str> {
    Some(match key {
        "GameDB" => "iroriGameDb",
        "VNDB" => "iroriVndb",
        "Wikipedia" => "iroriWikipedia",
        "Lutris" => "iroriLutris",
        _ => return None,
    })
}

const PLAYBACK: [&str; 4] = [
    "iroriAmbientMedia.scope",
    "iroriAmbientMedia.gamePreviews",
    "iroriAmbientMedia.previewDelayMs",
    "iroriAmbientMedia.storeTrailerFallback",
];
const IMAGES: [&str; 2] = ["iroriPhysicalMediaLogos", "iroriUi.programIconArt"];
const AUDIO: [&str; 5] = [
    "iroriAmbientMedia.previewSound",
    "iroriAmbientMedia.previewVolume",
    "iroriAmbientMedia.collectionMusic",
    "iroriAmbientMedia.themeMusic",
    "iroriAmbientMedia.musicVolume",
];

impl MediaPage {
    pub(super) fn reveal(&mut self, path: &'static str) {
        self.display = path.starts_with("iroriAmbientMedia.") || IMAGES.contains(&path);
        if let Some(provider) = Provider::ALL.into_iter().find(|p| p.contains(path)) {
            self.provider = Some(provider);
            self.reveal.set(Some(provider.field()));
        } else {
            if !self.display
                && !matches!(
                    path,
                    "iroriAutoFillArtwork" | "panel.artwork-backlog" | "panel.score-refresh"
                )
            {
                self.priority = true;
            }
            self.reveal.set(Some(path));
        }
    }

    // Reveal a newly opened, moved or searched item after layout. Use only the
    // necessary offset, so a visible row stays put and the wheel remains free.
    fn target(&self, name: &'static str, content: impl IntoElement) -> Div {
        let wrapper = div().w_full().min_w_0().child(content);
        if self.reveal.get() != Some(name) {
            return wrapper;
        }
        let scroll = self.scroll.clone();
        let pending = self.reveal.clone();
        wrapper.on_children_prepainted(move |items, window, _| {
            if pending.get() != Some(name) {
                return;
            }
            pending.set(None);
            let Some(item) = items.first() else { return };
            let frame = scroll.bounds();
            let margin = window.rem_size() * 0.6;
            let top = item.top() - frame.top() - margin;
            let bottom = item.bottom() - frame.bottom() + margin;
            let delta = if top < Pixels::ZERO || (bottom > Pixels::ZERO && top < bottom) {
                top
            } else {
                bottom.max(Pixels::ZERO)
            };
            if delta != Pixels::ZERO {
                let mut offset = scroll.offset();
                offset.y -= delta;
                scroll.set_offset(offset);
                window.refresh();
            }
        })
    }
}

#[derive(Clone, Copy)]
struct ProviderState {
    linked: bool,
    active: bool,
    size: Option<u64>,
}

impl SettingsForm {
    pub(crate) fn media_scroll(&self) -> &ScrollHandle {
        &self.media.scroll
    }

    pub(crate) fn step_media_tab(&mut self, cx: &mut Context<Self>) {
        self.media.display = !self.media.display;
        self.media.scroll.set_offset(Default::default());
        self.media.reveal.set(None);
        cx.notify();
    }

    fn provider_state(&self, provider: Provider, cx: &Context<Self>) -> ProviderState {
        let (linked, enabled) = match provider {
            Provider::Roms => (
                self.panels
                    .get(provider.field())
                    .cloned()
                    .and_then(|v| v.downcast::<ScreenScraperPanel>().ok())
                    .is_some_and(|panel| panel.read(cx).connected())
                    && !backend(cx).screenscraper_progress().needs_login,
                backend(cx).settings.app().screenscraper.enabled,
            ),
            Provider::Grid => (backend(cx).steamgrid_key_saved_cached(), true),
            Provider::Igdb => (
                self.panels
                    .get(provider.field())
                    .cloned()
                    .and_then(|v| v.downcast::<crate::igdb::IgdbPanel>().ok())
                    .is_some_and(|panel| panel.read(cx).connected()),
                self.bool_value("iroriIgdb"),
            ),
            Provider::Local => {
                let size = self
                    .panels
                    .get("panel.launchbox")
                    .cloned()
                    .and_then(|v| v.downcast::<LaunchBoxPanel>().ok())
                    .and_then(|p| p.read(cx).stored_size())
                    .flatten();
                return ProviderState {
                    linked: size.is_some(),
                    active: size.is_some() && self.bool_value("iroriLaunchBox"),
                    size,
                };
            }
        };
        ProviderState {
            linked,
            active: linked && enabled,
            size: None,
        }
    }

    fn provider_status(
        &self,
        item: Provider,
        state: ProviderState,
        cx: &Context<Self>,
    ) -> SharedString {
        if item == Provider::Roms {
            let progress = backend(cx).screenscraper_progress();
            if progress.needs_login {
                return t("settings.media.unlinked");
            } else if progress.active && !backend(cx).is_online() {
                return t("settings.media.wait_online");
            } else if progress.quota_reached {
                return t_args(
                    "settings.screenscraper.quota",
                    &[("remaining", "0"), ("max", "–")],
                );
            } else if progress.paused {
                return t("settings.screenscraper.paused");
            } else if progress.active {
                return t_args(
                    "settings.screenscraper.progress",
                    &[
                        ("done", &progress.done.to_string()),
                        ("total", &progress.total.to_string()),
                    ],
                );
            }
        }
        if !state.linked {
            if item == Provider::Local {
                t("settings.media.no_catalog")
            } else {
                t("settings.media.unlinked")
            }
        } else if !state.active {
            t("settings.hud.mode.disabled")
        } else if let Some(size) = state.size {
            t_args(
                "settings.launchbox.stored_badge",
                &[("size", &irori_core::util::format_bytes(size))],
            )
        } else {
            t("settings.screenscraper.connected")
        }
    }

    fn media_card(&self, item: Provider, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let (id, description, icon, color) = item.card(cx);
        let sel = self.media.provider == Some(item);
        let state = self.provider_state(item, cx);
        let status = self.provider_status(item, state, cx);
        let action = if sel {
            t("settings.media.close")
        } else if state.linked || item == Provider::Local {
            t("settings.game_defaults.wine.manage")
        } else {
            t("settings.screenscraper.login")
        };
        let tint = c
            .secondary
            .blend(color.opacity(if sel { 0.16 } else { 0.075 }));
        let ink = legible(color, &[tint, c.secondary], TEXT_CONTRAST, cx);
        let muted = legible(c.muted, &[tint, c.secondary], TEXT_CONTRAST, cx);
        v_flex()
            .id(id)
            .role(gpui_kit::Role::Button)
            .aria_label(item.name())
            .aria_description(status.clone())
            .aria_expanded(sel)
            .debug_selector(move || id.into())
            .flex_1()
            .min_w_0()
            .min_h(rems(10.2))
            .gap_2()
            .p_3p5()
            .rounded(rems(0.9))
            .border_1()
            .border_color(if sel { color } else { c.hairline })
            .bg(gpui_kit::linear_gradient(
                135.,
                gpui_kit::linear_color_stop(tint, 0.),
                gpui_kit::linear_color_stop(c.secondary, 1.),
            ))
            .cursor_pointer()
            .keyboard_focusable(cx)
            .hover(move |d| d.border_color(color.opacity(0.75)))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(icon_halo(icon, color, rems(1.95), cx).rounded(rems(0.65)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_right()
                            .text_size(rems(0.67))
                            .text_color(if state.active { c.success_fg } else { muted })
                            .child(status),
                    ),
            )
            .child(div().font_semibold().child(item.name()))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .text_color(muted)
                    .child(description),
            )
            .child(div().flex_1())
            .child(
                h_flex()
                    .debug_selector(move || format!("{id}-action"))
                    .items_center()
                    .text_xs()
                    .font_semibold()
                    .text_color(ink)
                    .gap_1()
                    .child(action)
                    .child(
                        Icon::new(if sel {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .small(),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.media.provider = (!sel).then_some(item);
                this.media.reveal.set((!sel).then_some(item.field()));
                cx.notify();
            }))
    }

    fn media_details(
        &self,
        item: Provider,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut rows = group_panel(cx).rounded(rems(0.9));
        for &field in fields {
            if item.contains(field.path)
                && (field.path != "iroriIgdb" || self.provider_state(item, cx).linked)
            {
                rows = rows.child(self.render_next_row(
                    &[field],
                    &mut 0,
                    (false, true, false),
                    window,
                    cx,
                ));
            }
        }
        self.media.target(item.field(), rows)
    }

    fn display_group(
        &self,
        title: SharedString,
        icon: IconName,
        paths: &[&'static str],
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut panel = group_panel(cx).rounded(rems(0.9)).child(
            h_flex()
                .px_4()
                .py_3()
                .gap_2()
                .font_semibold()
                .child(Icon::new(icon).text_color(cx.theme().primary))
                .child(title),
        );
        for path in paths {
            if let Some(field) = fields.iter().copied().find(|f| f.path == *path) {
                let row = self.render_field(field, true, window, cx);
                panel = panel
                    .child(hairline(cx))
                    .child(self.media.target(path, row));
            }
        }
        panel
    }

    fn display_page(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let playback = self.display_group(
            t("settings.media.playback"),
            IconName::Monitor,
            &PLAYBACK,
            fields,
            window,
            cx,
        );
        let images = self.display_group(
            t("settings.media.images"),
            IconName::Image,
            &IMAGES,
            fields,
            window,
            cx,
        );
        let sound = self.display_group(
            t("settings.media.audio"),
            IconName::Volume2,
            &AUDIO,
            fields,
            window,
            cx,
        );
        if viewport_rem(window) < 73. {
            v_flex().gap_3().child(playback).child(images).child(sound)
        } else {
            h_flex()
                .w_full()
                .gap_3()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .child(playback)
                        .child(images),
                )
                .child(div().flex_1().min_w_0().child(sound))
        }
    }

    pub(super) fn media_page(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tabs = CapsuleTabs::new("media-tabs")
            .child(CapsuleTab::new(t("settings.group.library")).debug_selector("media-library"))
            .child(CapsuleTab::new(t("settings.media.display")).debug_selector("media-display"))
            .selected_index(usize::from(self.media.display))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                if (*ix == 1) != this.media.display {
                    this.step_media_tab(cx);
                }
            }));
        let mut body = v_flex().w_full().min_w_0().gap_3().child(tabs);
        if self.media.display {
            return body.child(self.display_page(fields, window, cx));
        }
        // Recompute from the current frame. A cached canvas measurement would
        // leave the grid one frame behind on resize or interface scale changes.
        let room = (viewport_rem(window) - 22.).min(61.5);
        let cols = match grid_columns(room, 11.6, 0.75, 4) {
            4 => 4,
            2 | 3 => 2,
            _ => 1,
        };
        body = body
            .child(self.library_art(fields, window, cx))
            .child(self.provider_heading());
        for group in Provider::ALL.chunks(cols) {
            body = body.child(
                h_flex().items_stretch().w_full().gap_3().children(
                    group
                        .iter()
                        .map(|&item| self.media_card(item, cx).into_any_element()),
                ),
            );
            if let Some(selected) = self.media.provider.filter(|p| group.contains(p)) {
                body = body.child(self.media_details(selected, fields, window, cx));
            }
        }
        body.child(self.priority_rows(fields, window, cx))
    }
}
