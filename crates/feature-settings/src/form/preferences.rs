//! Page composition only. All controls still use the settings registry.
mod banner;
#[cfg(test)]
mod tests;

use super::{SettingsForm, control_helpers::viewport_rem};
use crate::{
    appearance::AppearancePreview,
    registry::{FieldSection, FieldSpec, PanelLayoutMode},
    widgets::group_panel,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::settings::LibraryLayout;
use irori_ui::{
    Route,
    components::{CapsuleBtn, CapsuleBtnExt as _, CapsuleTab, CapsuleTabs, GameCover},
    i18n::t,
    models, navigate,
    style::KeyboardFocusable as _,
    surface::icon_halo,
    theme::UiColors,
};

const LOOK: [(&str, &str); 4] = [
    ("look-tab-0", "settings.group.theme"),
    ("look-tab-1", "settings.pref.background"),
    ("look-tab-2", "settings.group.interface"),
    ("look-tab-3", "settings.pref.game"),
];
const SCREEN: [(&str, &str); 4] = [
    ("big-screen-start", "settings.pref.start_sound"),
    ("big-screen-look", "settings.pref.visual"),
    ("big-screen-nav", "settings.big_screen.navigation"),
    ("big-screen-game", "settings.big_screen.during"),
];

fn area(f: &FieldSpec) -> &'static str {
    match f.path {
        "noTrayIcon" | "exitToTray" | "startInTray" | "minimizeOnLaunch" => "settings.pref.tray",
        "panel.removedGames" => "settings.field.panel_removed_games.label",
        "iroriUi.translucency" => "settings.field.ui_translucency.label",
        "iroriUi.accentColor" => "settings.field.ui_accent_color.label",
        "iroriUi.wallpaperColors" | "iroriUi.wallpaperColorsFile" => {
            "settings.field.ui_wallpaper_colors.label"
        }
        "iroriBigPicture.sounds"
        | "iroriBigPicture.soundVolume"
        | "iroriBigPicture.customSoundPack" => "settings.field.nav_sounds.label",
        "iroriBigPicture.idleMinutes" | "iroriBigPicture.idleScreen" => {
            "settings.field.idle_screen.label"
        }
        "iroriUi.bigPictureScale" | "iroriUi.bigPictureFullscreen" => "settings.group.display",
        "panel.big-screen-navigation" => "settings.big_screen.navigation",
        "panel.overlay" | "iroriOverlay.toggleTrigger" => "settings.big_screen.during",
        "iroriUi.bigPictureHoldButton"
        | "startInConsoleMode"
        | "iroriUi.bigPictureOnController"
        | "iroriUi.bigPictureInGameMode" => "settings.big_screen.access",
        "iroriNews"
        | "iroriDeals"
        | "iroriRecomps"
        | "iroriRecompsCatalogUrl"
        | "iroriLaunchersRescan"
        | "disablePlaytimeSync"
        | "iroriUi.trailerAutoplay" => "settings.pref.stores",
        _ => f.group,
    }
}

fn tab(key: &str) -> usize {
    match key {
        "settings.group.background"
        | "settings.field.ui_translucency.label"
        | "settings.group.big_picture" => 1,
        "settings.group.interface"
        | "settings.group.library_look"
        | "settings.big_screen.navigation" => 2,
        "settings.big_screen.during" => 3,
        _ => 0,
    }
}

fn folded(key: &str) -> bool {
    matches!(
        key,
        "settings.group.paths_system"
            | "settings.group.danger_zone"
            | "settings.group.new_installs"
            | "settings.pref.stores"
            | "settings.field.panel_removed_games.label"
    )
}

/// Sort by row first, so small displays keep primary groups ahead of disclosures.
fn position(key: &str) -> (u8, bool) {
    match key {
        "settings.pref.tray"
        | "settings.group.library"
        | "settings.field.nav_sounds.label"
        | "settings.field.ui_accent_color.label"
        | "settings.field.ui_translucency.label"
        | "settings.group.library_look" => (0, true),
        "settings.group.paths_system"
        | "settings.group.new_installs"
        | "settings.group.display" => (1, false),
        "settings.group.quick_launch"
        | "settings.field.ui_wallpaper_colors.label"
        | "settings.field.idle_screen.label"
        | "settings.pref.stores" => (1, true),
        "settings.field.panel_removed_games.label" | "settings.group.danger_zone" => (2, false),
        _ => (0, false),
    }
}

impl SettingsForm {
    pub(super) fn reveal_preference(&mut self, f: &FieldSpec) {
        let key = area(f);
        if f.section == FieldSection::Appearance {
            self.look_tab = tab(key);
        } else if crate::layout::subtab_of(f) == Some("big-picture") {
            self.screen_tab = tab(key);
        }
        if folded(key) {
            self.pref_open.insert(key);
        }
    }

    pub(crate) fn step_preference_tab(
        &mut self,
        appearance: bool,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let (index, len) = if appearance {
            (&mut self.look_tab, LOOK.len())
        } else {
            (&mut self.screen_tab, SCREEN.len())
        };
        *index = (*index as isize + delta).rem_euclid(len as isize) as usize;
        cx.notify();
    }

    fn preference_tabs(&self, appearance: bool, cx: &mut Context<Self>) -> CapsuleTabs {
        let (items, current) = if appearance {
            (LOOK, self.look_tab)
        } else {
            (SCREEN, self.screen_tab)
        };
        CapsuleTabs::new("preference-tabs")
            .children(items.map(|(id, key)| CapsuleTab::new(t(key)).debug_selector(id)))
            .selected_index(current)
            .on_click(cx.listener(move |this, index: &usize, _, cx| {
                if appearance {
                    this.look_tab = *index;
                } else {
                    this.screen_tab = *index;
                }
                cx.notify();
            }))
    }

    fn library_modes(&self, cx: &mut Context<Self>) -> Div {
        let current = models(cx).settings.read(cx).app.ui.library_layout;
        let modes = [
            (
                LibraryLayout::Grid,
                t("settings.option.library_layout.grid"),
            ),
            (
                LibraryLayout::List,
                t("settings.option.library_layout.list"),
            ),
            (
                LibraryLayout::Focus,
                t("settings.option.library_layout.focus"),
            ),
        ];
        h_flex()
            .gap_2()
            .flex_wrap()
            .justify_between()
            .child(
                CapsuleTabs::new("pref-mode")
                    .selected_index(
                        modes
                            .iter()
                            .position(|(mode, _)| *mode == current)
                            .unwrap_or(0),
                    )
                    .children(
                        modes
                            .iter()
                            .map(|(_, label)| CapsuleTab::new(label.clone())),
                    )
                    .on_click(cx.listener(move |_, ix: &usize, w, cx| {
                        crate::appearance::set_ui(w, cx, |p| p.library_layout = modes[*ix].0);
                        cx.notify();
                    })),
            )
            .child(
                CapsuleBtn::outline("library-look-entry", t("settings.appearance.open_look"))
                    .btn_icon(IconName::Palette)
                    .on_press(|_, w, cx| irori_ui::hooks::open_library_look(w, cx)),
            )
    }

    /// The game-page and artwork links work even on builds without the optional
    /// detail-row and badge preferences.
    fn game_pages(&self, cx: &mut Context<Self>) -> Div {
        let games = AppearancePreview::games(cx);
        let c = UiColors::of(cx);
        group_panel(cx)
            .debug_selector(|| "pref-game-pages".into())
            .when(games.is_empty(), |d| {
                d.child(
                    div()
                        .p_4()
                        .text_color(c.muted)
                        .child(t("settings.pref.no_games")),
                )
            })
            .children(games.into_iter().enumerate().map(|(index, game)| {
                let id = game.id();
                let art = id.clone();
                h_flex()
                    .id(("pref-game", index))
                    .w_full()
                    .flex_wrap()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .items_center()
                    .when(index > 0, |d| d.border_t_1().border_color(c.hairline))
                    .child(GameCover::new(game.clone()).width(rems(2.5)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(8.))
                            .text_sm()
                            .font_semibold()
                            .child(game.title.clone()),
                    )
                    .child(
                        CapsuleBtn::ghost("pref-game-art", t("settings.game.section.artwork"))
                            .btn_icon(IconName::Image)
                            .on_press(move |_, _, cx| {
                                navigate(Route::GameSettings(art.clone(), "art".into()), cx)
                            }),
                    )
                    .child(
                        CapsuleBtn::outline("pref-open-game", t("settings.pref.game"))
                            .btn_icon(IconName::ChevronRight)
                            .on_press(move |_, _, cx| navigate(Route::Game(id.clone()), cx)),
                    )
            }))
    }

    fn preference_group(
        &self,
        key: &'static str,
        fields: &[&'static FieldSpec],
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let (icon, tone, label) = match key {
            "settings.group.library" => (
                IconName::LibraryBig,
                c.info,
                "settings.big_screen.navigation",
            ),
            "settings.big_screen.navigation" | "settings.big_screen.during" => {
                (IconName::Gamepad2, c.primary, key)
            }
            "settings.group.display" => (IconName::Monitor, c.success, key),
            "settings.group.quick_launch" => (IconName::Keyboard, c.success, key),
            "settings.group.danger_zone" => (IconName::RotateCcw, c.danger, key),
            "settings.group.tray_and_window" | "settings.big_screen.access" => {
                (IconName::AppWindow, c.primary, key)
            }
            "settings.pref.tray" => (IconName::Monitor, c.info, key),
            "settings.field.nav_sounds.label" => (IconName::Volume2, c.info, key),
            "settings.field.idle_screen.label" => (IconName::Moon, c.success, key),
            "settings.group.theme" => (IconName::Palette, c.primary, "settings.pref.palettes"),
            "settings.field.ui_wallpaper_colors.label" | "settings.group.background" => {
                (IconName::Image, c.success, key)
            }
            "settings.field.ui_accent_color.label" => (IconName::Palette, c.info, key),
            "settings.group.big_picture" => (IconName::Layers, c.primary, "settings.pref.visual"),
            _ => (IconName::Folder, c.primary, key),
        };
        let head = h_flex()
            .w_full()
            .gap_2()
            .px_4()
            .py_3()
            .items_center()
            .child(icon_halo(icon, tone, rems(1.8), cx).rounded(rems(0.6)))
            .child(div().flex_1().min_w_0().font_semibold().child(t(label)))
            .when(
                matches!(
                    key,
                    "settings.big_screen.navigation" | "settings.big_screen.during"
                ),
                |d| {
                    d.child(
                        CapsuleBtn::ghost("go-controller", t("settings.big_screen.more_controls"))
                            .xs()
                            .btn_icon(IconName::ChevronRight)
                            .on_press(|_, _, cx| {
                                navigate(Route::Settings("controller/overview".into()), cx)
                            }),
                    )
                },
            );
        let collapsed = folded(key) && !self.pref_open.contains(key);
        let mut card = group_panel(cx)
            .rounded(rems(0.9))
            .min_w_0()
            .debug_selector(move || format!("pref-{key}"));
        if folded(key) {
            card = card.child(
                head.id(key)
                    .debug_selector(move || format!("pref-open-{key}"))
                    .role(gpui_kit::Role::Button)
                    .aria_expanded(!collapsed)
                    .aria_label(t(label))
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .bg(c.secondary)
                    .hover(|d| d.bg(c.secondary.blend(c.primary.opacity(0.055))))
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .text_color(c.muted),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.pref_open.remove(key) {
                            this.pref_open.insert(key);
                        }
                        cx.notify();
                    })),
            );
        } else {
            card = card.child(head);
        }
        if collapsed {
            return card;
        }
        for &f in fields.iter().filter(|f| area(f) == key) {
            let path = f.path;
            // The overlay renders its own trigger selector and remapping actions.
            if path == "iroriOverlay.toggleTrigger" {
                continue;
            }
            let content = if matches!(
                f.kind.panel_layout(),
                Some(PanelLayoutMode::FullBleed | PanelLayoutMode::Standalone)
            ) || matches!(path, "panel.big-screen-navigation" | "panel.overlay")
            {
                div()
                    .id(gpui_kit::ElementId::Name(format!("row-{path}").into()))
                    .debug_selector(move || format!("row-{path}"))
                    .w_full()
                    .min_w_0()
                    .when(
                        matches!(path, "panel.big-screen-navigation" | "panel.overlay"),
                        |d| d.p_3(),
                    )
                    .children(self.panels.get(path).cloned())
                    .into_any_element()
            } else {
                self.render_next_row(&[f], &mut 0, (false, narrow, false), window, cx)
            };
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(content),
            );
        }
        if self.subtab == Some("app") && key == "settings.group.tray_and_window" {
            card = card.child(
                h_flex()
                    .px_4()
                    .py_3()
                    .justify_between()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(div().text_sm().child(t("settings.pref.tv")))
                    .child(
                        CapsuleBtn::outline(
                            "pref-open-big-screen",
                            t("settings.group.big_picture"),
                        )
                        .btn_icon(IconName::Monitor)
                        .debug("pref-open-big-screen")
                        .on_press(|_, _, cx| {
                            navigate(Route::Settings("general/big-picture".into()), cx)
                        }),
                    ),
            );
        }
        card
    }

    pub(super) fn preferences(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let appearance = fields[0].section == FieldSection::Appearance;
        let screen = self.subtab == Some("big-picture");
        let mut out = v_flex().w_full().min_w_0().gap_3();
        if !appearance {
            out = out.child(self.pref_banner(window, cx));
        }
        if appearance || screen {
            out = out.child(self.preference_tabs(appearance, cx));
        } else if self.subtab == Some("library") {
            out = out.child(self.library_modes(cx));
        }
        if appearance && self.look_tab == 3 {
            return out.child(self.game_pages(cx));
        }
        let mut keys = Vec::new();
        for f in fields {
            let key = area(f);
            if !keys.contains(&key)
                && (!appearance || tab(key) == self.look_tab)
                && (!screen || tab(key) == self.screen_tab)
            {
                keys.push(key);
            }
        }
        keys.sort_by_key(|key| position(key));
        let width = viewport_rem(window);
        let split = width >= crate::appearance::APPEARANCE_SPLIT_REM
            && keys.iter().any(|key| position(key).1)
            && keys.iter().any(|key| !position(key).1);
        let column = || v_flex().flex_1().min_w_0().gap_3();
        let (mut left, mut right) = (column(), column());
        for key in keys {
            let card = self.preference_group(key, fields, split || width < 60., window, cx);
            if !split {
                out = out.child(card);
            } else if position(key).1 {
                right = right.child(card);
            } else {
                left = left.child(card);
            }
        }
        if split {
            out = out.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap_3()
                    .child(left)
                    .child(right),
            );
        }
        out
    }
}
