//! Game page tracks and the safe transition back to the host page.
use super::{Block, GamePage, Header, InfoTab, info};
use gpui_kit::{Context, Window};
use irori_settings_schema::settings::UiPrefs;
use irori_ui::pack_theme::scenes::{
    Compiled, Facts, Kind,
    geometry::{GameFlow, Viewport},
};

pub(crate) const PAGE_DEFAULT_WIDTH_REM: f32 = 88.;
pub(crate) use irori_ui::pack_theme::regions::{ULTRAWIDE_REM, page_pad_x_rem, side_column_rem};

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
    pub(super) fn game_flow<'a>(
        &self,
        scenes: &'a Compiled,
        ui: &UiPrefs,
        game: &irori_core::GameInfo,
        window: &Window,
    ) -> Option<GameFlow<'a>> {
        if self.panel.is_some() {
            return None;
        }
        let scene = scenes.0.get("desktop.game")?;
        let facts = Facts {
            media: !self.screenshots_slice().is_empty()
                || self.extra.ready().is_some_and(|e| !e.videos.is_empty()),
            installed: game.is_installed,
            achievements: self.achievements.ready().is_some_and(|a| !a.is_empty()),
            provider: self.has_ext_slots(),
            // Named widgets are keyed by provider, even if the only remaining
            // provider is pinned to the second or third widget.
            provider_count: scene
                .cards
                .as_ref()
                .filter(|b| !b.sections.is_empty())
                .map_or_else(|| Some(self.ext_slots.sections().len()), |_| None),
            loading: Some(matches!(self.extra, crate::load::Load::Loading)),
            ..irori_ui::pack_theme::scene::facts(window)
        };
        GameFlow::resolve(
            scene,
            Viewport::content(self.page_width.get().into(), window.rem_size().into()),
            facts,
            ui.scenes.get("desktop.game")?,
        )
    }

    pub(super) fn resolve_page(
        &mut self,
        prefs: &irori_settings_schema::settings::UiPrefs,
        scene: Option<&GameFlow<'_>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let watches_motion = scene.is_some_and(|flow| {
            flow.motion
                && flow.intensity != 0
                && flow
                    .scene
                    .motion
                    .as_ref()
                    .is_some_and(|m| !m.rules.is_empty())
        });
        if watches_motion {
            self.scene_watch.get_or_insert_with(|| {
                Box::new(irori_ui::motion::observe_interruptions(
                    window,
                    cx,
                    |view| view.scene_motion.interrupt(),
                ))
            });
        } else {
            self.scene_watch = None;
        }
        if scene.is_none() {
            self.scene_motion = Default::default();
        }
        self.layout = if scene.is_none() && self.panel.is_none() && prefs.pack_layout.game_page {
            irori_ui::pack_theme::active_layout(prefs, cx).game_page
        } else {
            None
        };
        let width = irori_ui::pack_theme::scenes::geometry::Viewport::content(
            self.page_width.get().into(),
            window.rem_size().into(),
        )
        .usable_rem();
        self.header_rem = self.layout.and_then(|page| {
            let (wide, side) = page.tracks(width);
            (wide && page.header == Header::Compact).then_some(side)
        });
        if self.slot_focus.contains_focused(window, cx)
            && (!self.has_ext_slots()
                || self.tab != InfoTab::About
                || !scene.map_or_else(
                    || self.layout.is_some_and(|p| p.visible(Block::Extensions)),
                    |s| {
                        s.plan.nodes.iter().any(|p| {
                            p.kind == Kind::Extensions
                                || p.style.widget.and_then(|w| w.slot()).is_some()
                        })
                    },
                ))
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
