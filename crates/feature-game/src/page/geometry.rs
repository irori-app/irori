//! Game page tracks and the safe transition back to the host page.
use super::{Block, GamePage, Header, InfoTab, info};
use gpui_kit::{Context, Window};

pub(crate) const PAGE_DEFAULT_WIDTH_REM: f32 = 88.;
pub(crate) const ULTRAWIDE_REM: f32 = 112.;
pub(crate) const SUPERWIDE_REM: f32 = 155.;

/// Horizontal page padding (in rem) scaled smoothly across window widths.
pub(crate) fn page_pad_x_rem(page_rem: f32) -> f32 {
    if page_rem < 45. {
        1.0
    } else if page_rem < ULTRAWIDE_REM {
        2.0
    } else if page_rem < SUPERWIDE_REM {
        2.5
    } else {
        3.0
    }
}

/// Width of the inspector side column (in rem) when the body uses two columns.
pub(crate) fn side_column_rem(page_rem: f32) -> f32 {
    if page_rem >= SUPERWIDE_REM {
        28.5
    } else if page_rem >= ULTRAWIDE_REM {
        25.5
    } else if page_rem >= 66. {
        22.5
    } else {
        20.5
    }
}

/// Available width (in rem) for the main column (Cinema Media and info tabs).
pub(crate) fn main_column_rem(page_rem: f32) -> f32 {
    let inner = (page_rem - 2.0 * page_pad_x_rem(page_rem)).max(0.);
    if page_rem >= info::TWO_COLUMN_REM {
        (inner - side_column_rem(page_rem) - 1.5).max(0.)
    } else {
        inner
    }
}

impl GamePage {
    pub(super) fn resolve_page(
        &mut self,
        prefs: &irori_core::settings::UiPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.layout = if self.panel.is_none() && prefs.pack_layout.game_page {
            irori_ui::pack_theme::active_layout(prefs, cx).game_page
        } else {
            None
        };
        let width = self.page_width.get() / window.rem_size();
        self.header_rem = self.layout.and_then(|page| {
            let (wide, side) = page.tracks(width);
            (wide && page.header == Header::Compact).then_some(side)
        });
        if self.slot_focus.contains_focused(window, cx)
            && (!self.has_ext_slots()
                || self.tab != InfoTab::About
                || !self.layout.is_some_and(|p| p.visible(Block::Extensions)))
        {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn available_shelf(&self, page: f32) -> f32 {
        let Some(layout) = self.layout else {
            return super::main_column_rem(page);
        };
        let (wide, side) = layout.tracks(page);
        let inspector = if wide && self.header_rem.is_none() {
            side + 1.5
        } else {
            0.
        };
        (page - 2. * page_pad_x_rem(page) - inspector).max(0.)
    }
}
