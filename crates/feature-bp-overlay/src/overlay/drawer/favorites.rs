//! The editable shortcut order belongs to the user. Device availability only
//! filters the session view, never the saved order.

use gpui_kit::{App, Context, SharedString};
use irori_ui::i18n::t;

use super::{DrawerItem, DrawerRow, OverlayDrawerView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Favorite {
    Fps,
    Hud,
    PowerProfile,
    Volume,
    Brightness,
    Captures,
}

const MAX_FAVORITES: usize = 3;
impl Favorite {
    const ALL: [Self; 6] = [
        Self::Fps,
        Self::Hud,
        Self::PowerProfile,
        Self::Volume,
        Self::Brightness,
        Self::Captures,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::Hud => "hud",
            Self::PowerProfile => "power_profile",
            Self::Volume => "volume",
            Self::Brightness => "brightness",
            Self::Captures => "capture",
        }
    }

    pub(super) fn label(self) -> SharedString {
        match self {
            Self::Fps => t("bigpicture.overlay.drawer.session_cap"),
            Self::Hud => SharedString::new_static("MangoHud"),
            Self::PowerProfile => t("bigpicture.overlay.drawer.power_profile"),
            Self::Volume => t("bigpicture.overlay.drawer.game_volume"),
            Self::Brightness => t("bigpicture.system.brightness"),
            Self::Captures => t("bigpicture.overlay.drawer.captures"),
        }
    }

    pub(super) fn from_saved(settings: Option<&[String]>) -> Vec<Self> {
        let Some(keys) = settings else {
            return vec![Self::Fps, Self::Hud, Self::Volume];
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
            .chain(Favorite::ALL.iter().filter(|f| !self.favorites.contains(f)))
            .map(|&f| DrawerItem::plain(DrawerRow::Favorite(f)))
            .collect()
    }

    pub(super) fn session_shortcuts(&self) -> Vec<DrawerItem> {
        let live = self.live_items();
        self.favorites
            .iter()
            .filter_map(|f| {
                Some(DrawerItem::plain(match f {
                    Favorite::Fps => live
                        .iter()
                        .find(|item| {
                            matches!(item.row, DrawerRow::SessionFps | DrawerRow::GsFpsLimit)
                        })?
                        .row
                        .clone(),
                    Favorite::Hud if self.live.hud.is_some() => DrawerRow::SessionHud,
                    Favorite::PowerProfile if self.power_profile_available() => {
                        DrawerRow::PowerProfile
                    }
                    Favorite::Volume if self.game_audio.game.is_some() => DrawerRow::GameVolume,
                    Favorite::Brightness if self.brightness.is_some() => DrawerRow::Brightness,
                    Favorite::Captures => DrawerRow::OpenCaptures,
                    _ => return None,
                }))
            })
            .collect()
    }

    pub(super) fn edit_favorite(
        &mut self,
        favorite: Favorite,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        if favorite.edit(&mut self.favorites, step) {
            let keys = self.favorites.iter().map(|f| f.key().to_string()).collect();
            irori_ui_dialogs::controller_ui::overlay_shortcuts::save_overlay(cx, |overlay| {
                overlay.favorites = Some(keys);
            });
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
        let mut pins = Favorite::from_saved(None);
        assert!(!Captures.edit(&mut pins, 0));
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
        assert_eq!(Favorite::from_saved(Some(&keys)), [Hud, Fps, Captures]);
    }
}
