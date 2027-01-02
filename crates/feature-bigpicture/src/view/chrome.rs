//! The frame around every screen: the [`top_bar`] and the bottom bar of button hints, drawn as the
//! buttons of the controller in hand (Xbox, PlayStation, Nintendo) or as keys
//! when there is none.

mod hints;
mod top_bar;

use gpui_kit::{App, Context, SharedString};
use irori_services::screenscraper::RomMedia as _;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::{t, t_args};

use super::BigPictureView;
pub(super) use super::glyphs::{active_kind, glyph};
use super::row_helpers::{bp_dot, bp_tint};

/// A hint: the buttons (one, or a pair such as LB RB) and what they do.
pub(super) type Hint = (Vec<GamepadInput>, SharedString);

impl BigPictureView {
    /// `(total_active, store_paused, all_paused)` across store and web queues.
    pub(super) fn downloads_pause_state(cx: &App) -> (usize, bool, bool) {
        irori_ui_bigpicture::overlay_state::downloads_pause_state(cx)
    }

    pub(crate) fn downloads_summary(cx: &App) -> Option<SharedString> {
        if let Some(status) = irori_ui_bigpicture::overlay_state::downloads_summary(cx) {
            return Some(status);
        }
        let b = irori_ui::backend(cx);
        let p = b.metadata.screenscraper_progress();
        if p.active {
            return Some(if p.paused && !b.running_games().is_empty() {
                t("manage.setup.media.paused")
            } else {
                t_args(
                    "manage.setup.media.progress",
                    &[
                        ("done", &p.done.to_string()),
                        ("total", &p.total.to_string()),
                    ],
                )
            });
        }
        let n = b.metadata.media_review().0;
        if n > 0 {
            return Some(
                format!("ScreenScraper · {} ({n})", t("manage.rom_sources.review")).into(),
            );
        }
        None
    }

    fn toggle_offline_mode(&self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        b.set_working_offline(!b.working_offline());
        cx.notify();
    }
}
