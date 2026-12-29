//! Assemble native game controls into a prevalidated scene. The back button,
//! context menu and sticky primary controls live outside the author's tree.
use super::*;
use irori_ui::pack_theme::{
    scene,
    scenes::{Kind, geometry::GameFlow},
};

pub(super) struct Parts {
    pub title: Option<AnyElement>,
    pub actions: Option<AnyElement>,
    pub banner: Option<AnyElement>,
}

impl GamePage {
    pub(super) fn attach_hero_banner(
        &self,
        root: gpui_kit::Stateful<gpui_kit::Div>,
        url: &str,
        img: gpui_kit::Img,
        style: banner_style::HeroBannerStyle,
        bg: Hsla,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let im = img
            .image_cache(&self.image_cache)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .max_w_full()
            .max_h_full()
            .object_fit(style.media.fit.object_fit())
            .opacity(style.opacity);
        let anim = style
            .media
            .blur
            .is_none()
            .then(|| {
                irori_ui::animated_backdrop::animated_art_overlay(
                    url,
                    (HERO_BANNER_WIDTH, HERO_BANNER_WIDTH),
                    true,
                    gpui_kit::Pixels::ZERO,
                    style.media.fit.object_fit(),
                    style.opacity,
                    cx,
                )
            })
            .flatten();
        let g1 = linear_gradient(
            180.,
            linear_color_stop(bg.opacity(style.top_veil), 0.),
            linear_color_stop(bg.opacity(style.mid_veil), 0.64),
        );
        let g2 = linear_gradient(
            180.,
            linear_color_stop(bg.opacity(0.), 0.45),
            linear_color_stop(bg, 1.),
        );
        root.child(
            div()
                .debug_selector(|| "game-hero-banner-art".into())
                .absolute()
                .inset_0()
                .child(im),
        )
        .children(anim)
        .child(fill_layer().bg(g1))
        .child(fill_layer().bg(g2))
    }

    pub(super) fn composed_game(
        &mut self,
        flow: &GameFlow<'_>,
        game: &Arc<GameInfo>,
        mut parts: Parts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = cx.theme().mode.is_dark();
        let logos = models(cx).settings.read(cx).app.ui.show_hero_logos;
        let mut state = std::mem::take(&mut self.scene_motion);
        let content = scene::draw_game(flow, &mut state, window, cx, |item, window, cx| {
            let width = item.rect.width - item.style.inset.unwrap_or(0.) * 2.;
            let element = match item.kind {
                Kind::Title => parts.title.take(),
                Kind::Actions => parts.actions.take(),
                Kind::Banner => parts.banner.take(),
                Kind::Cover => self
                    .page_cover(game, dark, width, true, cx)
                    .map(IntoElement::into_any_element),
                Kind::Logo if logos && game.art_logo.is_some() => {
                    Some(self.render_hero_heading(game, 4., true, dark, true, cx))
                }
                Kind::Information => {
                    self.scene_rem = Some(width);
                    let body = self.render_body(game, window, cx);
                    self.scene_rem = None;
                    Some(body)
                }
                Kind::Media => self.render_focus_screenshots_strip(
                    ((width / 8.) as usize).clamp(1, 8),
                    window,
                    cx,
                ),
                Kind::Achievements => Some(self.render_bento_achievements(cx)),
                Kind::Extensions => self.extension_group(cx),
                Kind::Layer => flow
                    .scene
                    .root
                    .as_ref()
                    .and_then(|root| root.find(item.id))
                    .map(|node| {
                        let progress = self.achievements.ready().and(self.badge_progress);
                        let tag = scene::badge(
                            item.style.badge,
                            node.caption.clone().unwrap_or_default().into(),
                            &game.title,
                            game.is_installed,
                            progress,
                        );
                        tag.draw(
                            1.,
                            item.rect.height - 2. * item.style.inset.unwrap_or_default(),
                            self.ink.panel,
                            self.ink.text,
                        )
                        .into_any_element()
                    }),
                _ => None,
            };
            element.unwrap_or_else(|| div().into_any_element())
        });
        self.scene_motion = state;
        content
    }
}

pub(super) fn native_cover(
    el: gpui_kit::Div,
    game: &GameInfo,
    cover_w: f32,
    has_art: bool,
    window: &Window,
    cx: &App,
) -> gpui_kit::Div {
    use irori_ui::pack_theme::{
        scene,
        scenes::{Kind, motion::Event},
    };
    let effect = scene::desktop("desktop.game", cx).and_then(|(s, p)| {
        let mut f = scene::facts(window);
        f.installed = game.is_installed;
        f.media = has_art;
        s.playback(
            p,
            Some(Kind::Cover),
            Event::Select,
            f,
            scene::safety(window, cx),
        )
    });
    if effect.is_some() {
        div().w(rems(cover_w)).flex_shrink_0().child(scene::animate(
            el.into_any_element(),
            "scene-game-cover",
            effect,
            cx.theme().primary,
            false,
        ))
    } else {
        el
    }
}
