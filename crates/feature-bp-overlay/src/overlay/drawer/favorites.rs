//! The editable shortcut order belongs to the user. Device availability only
//! filters the session view, never the saved order.

use gpui_kit::{App, Context, SharedString};
use irori_ui::i18n::t;

use super::{DrawerItem, DrawerRow, OverlayDrawerView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Favorite {
    Fps,
    Hud,
    Volume,
    Brightness,
    Captures,
    HudSettings,
    FrameGen,
    Audio,
    Mic,
    Display,
    Controller,
    Profile,
    Power,
}

const MAX_FAVORITES: usize = 5;
impl Favorite {
    const ALL: [Self; 13] = [
        Self::Fps,
        Self::Hud,
        Self::Volume,
        Self::Brightness,
        Self::Captures,
        Self::HudSettings,
        Self::FrameGen,
        Self::Audio,
        Self::Mic,
        Self::Display,
        Self::Controller,
        Self::Profile,
        Self::Power,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::Hud => "hud",
            Self::Volume => "volume",
            Self::Brightness => "brightness",
            Self::Captures => "capture",
            Self::HudSettings => "hud-settings",
            Self::FrameGen => "frame-gen",
            Self::Audio => "audio",
            Self::Mic => "mic",
            Self::Display => "display",
            Self::Controller => "controller",
            Self::Profile => "profile",
            Self::Power => "power",
        }
    }

    pub(super) fn label(self) -> SharedString {
        match self {
            Self::Fps => t("bigpicture.overlay.drawer.session_cap"),
            Self::Hud => super::panel::external(),
            Self::Volume => t("bigpicture.overlay.drawer.game_volume"),
            Self::Brightness => t("bigpicture.system.brightness"),
            Self::HudSettings => t("bigpicture.perf.tab.hud"),
            Self::FrameGen => t("bigpicture.perf.tab.framegen"),
            Self::Audio => t("bigpicture.quick.tab.audio"),
            Self::Mic => t("bigpicture.overlay.drawer.microphone"),
            Self::Display => t("bigpicture.overlay.drawer.tab.system"),
            Self::Controller => t("bigpicture.quick.tab.controllers"),
            Self::Power => t("bigpicture.dock.power"),
            Self::Profile => t("bigpicture.overlay.drawer.quick_trial"),
            Self::Captures => t("bigpicture.overlay.drawer.captures"),
        }
    }

    pub(super) fn from_saved(settings: Option<&[String]>) -> Vec<Self> {
        let Some(keys) = settings else {
            return vec![
                Self::Hud,
                Self::Fps,
                if cfg!(target_os = "linux") {
                    Self::FrameGen
                } else {
                    Self::Profile
                },
                Self::Audio,
                Self::Captures,
            ];
        };
        let mut pins = Vec::new();
        for key in keys {
            if let Some(pin) = Self::ALL.into_iter().find(|f| f.key() == key)
                && !pins.contains(&pin)
            {
                pins.push(pin);
                if pins.len() == MAX_FAVORITES {
                    break;
                }
            }
        }
        pins
    }

    fn edit(self, pins: &mut Vec<Self>, step: isize) -> bool {
        if let Some(i) = pins.iter().position(|pin| *pin == self) {
            if step == 0 {
                pins.remove(i);
            } else {
                let next = (i as isize + step).rem_euclid(pins.len() as isize) as usize;
                pins.swap(i, next);
            }
        } else if step == 0 && pins.len() < MAX_FAVORITES {
            pins.push(self);
        } else {
            return false;
        }
        true
    }
}

impl OverlayDrawerView {
    pub(super) fn pin_blocked(&self, row: &DrawerRow) -> bool {
        matches!(row, DrawerRow::Favorite(f) if self.favorites.len() >= MAX_FAVORITES && !self.favorites.contains(f))
    }

    pub(super) fn favorite_items(&self) -> Vec<DrawerItem> {
        self.favorites
            .iter()
            .chain(Favorite::ALL.iter().filter(|f| {
                !self.favorites.contains(f)
                    && (cfg!(target_os = "linux")
                        || !matches!(f, Favorite::FrameGen | Favorite::Power))
            }))
            .map(|&f| DrawerItem::plain(DrawerRow::Favorite(f)))
            .collect()
    }

    pub(super) fn save_pins(&self, cx: &mut Context<Self>) {
        let game = self.game_id.key();
        let keys = self.favorites.iter().map(|f| f.key().to_owned()).collect();
        irori_ui_dialogs::controller_ui::overlay_shortcuts::save_overlay(cx, move |overlay| {
            overlay.game_favorites.insert(game, keys);
        });
    }

    pub(super) fn edit_favorite(
        &mut self,
        favorite: Favorite,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        if favorite.edit(&mut self.favorites, step) {
            self.save_pins(cx);
            self.restore_focus(Some(DrawerRow::Favorite(favorite)), cx);
            cx.notify();
        } else if step == 0 {
            // A touch activation need not be preceded by a mouse move. Make
            // the capacity warning follow that row even on first contact.
            self.restore_focus(Some(DrawerRow::Favorite(favorite)), cx);
            cx.notify();
        }
    }

    pub(super) fn focused_item(&self, cx: &App) -> Option<DrawerRow> {
        self.current_items(cx)
            .get(self.stack.focused_row())
            .map(|i| i.row.clone())
    }

    pub(super) fn restore_focus(&mut self, row: Option<DrawerRow>, cx: &App) {
        let Some(row) = row else { return };
        let ix = self
            .current_items(cx)
            .iter()
            .position(|i| match (&i.row, &row) {
                (
                    DrawerRow::SelectDevice {
                        id: a, input: x, ..
                    },
                    DrawerRow::SelectDevice {
                        id: b, input: y, ..
                    },
                ) => a == b && x == y,
                _ => i.row == row,
            })
            .unwrap_or(0);
        if ix != self.stack.focused_row() {
            self.stack.set_focused_row(ix);
            self.scroll.scroll_to_item(ix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Favorite::{self, *};

    #[test]
    fn favorites_survive_reorder_removal_and_adding_the_first_pin() {
        let mut pins = vec![Fps, Hud, Volume];
        assert!(!Brightness.edit(&mut Favorite::from_saved(None), 0));
        assert!(Volume.edit(&mut pins, 1));
        assert_eq!(pins, [Volume, Hud, Fps]);
        assert!(Hud.edit(&mut pins, 0));
        assert!(Captures.edit(&mut pins, 0));
        let keys = pins
            .iter()
            .map(|pin| pin.key().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(Favorite::from_saved(Some(&keys)), [Volume, Fps, Captures]);
        let mut pins = Favorite::from_saved(Some(&[]));
        assert!(pins.is_empty());
        assert!(Brightness.edit(&mut pins, 0));
        assert_eq!(pins, [Brightness]);
    }

    #[test]
    fn stale_and_repeated_pins_do_not_duplicate_menu_actions() {
        let keys = ["missing", "hud", "hud", "fps", "capture", "volume"].map(str::to_owned);
        assert_eq!(
            Favorite::from_saved(Some(&keys)),
            [Hud, Fps, Captures, Volume]
        );
    }
}
