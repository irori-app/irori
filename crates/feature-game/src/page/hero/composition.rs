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

    fn data_tile(
        &self,
        kind: irori_ui::pack_theme::scenes::Widget,
        game: &GameInfo,
        cx: &App,
    ) -> AnyElement {
        use irori_ui::pack_theme::{scenes::Widget, studio_art};
        let value: SharedString = match kind {
            Widget::Playtime => {
                let n = models(cx).library.read(cx).playtime_minutes(&self.id);
                crate::i18n::playtime_label(n, n > 0)
            }
            Widget::Store => irori_ui::i18n::runner_name(game.runner_ref()),
            _ => {
                let text = match kind {
                    Widget::Developer => game.developer.as_deref(),
                    Widget::Publisher => game.publisher.as_deref(),
                    Widget::Description => self.description_text(game, false),
                    _ => None,
                };
                text.filter(|s| !s.trim().is_empty())
                    .map(|s| s.chars().take(360).collect::<String>().into())
                    .unwrap_or_else(|| t("game.info.not_set"))
            }
        };
        studio_art::tile(kind, value, 1.)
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
        // Materialize the already-authorized widgets once. Each native
        // section has at most one interactive owner, even in repeated instances.
        let wants_slots =
            flow.plan.nodes.iter().any(|p| {
                p.kind == Kind::Extensions || p.style.widget.and_then(|w| w.slot()).is_some()
            });
        let mut slots = if wants_slots {
            self.render_named_slots(cx)
                .into_iter()
                .map(Some)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        use irori_ui::pack_theme::scenes::{
            Widget,
            templates::{Slot, pin},
        };
        let mut wanted = [false; 3];
        for ix in flow
            .plan
            .nodes
            .iter()
            .filter_map(|p| p.style.widget.and_then(|w| w.slot()))
        {
            wanted[ix] = true;
        }
        let mut pinned = pin_sections(
            &mut slots,
            wanted,
            std::array::from_fn(|i| pin(flow.scene.cards.as_deref(), i)),
        );
        let mut moved = Vec::new();
        for item in &flow.plan.nodes {
            if let Some(
                w @ (Widget::DetailsPanel
                | Widget::PlayHistory
                | Widget::Related
                | Widget::AboutCard),
            ) = item.style.widget
                && !moved.contains(&w)
            {
                moved.push(w)
            }
        }
        let mut rendered = [false; 4];
        let accent = cx.theme().primary;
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
                    let body = self.render_section(
                        game,
                        window,
                        cx,
                        &moved,
                        item.style.separate == Some(true),
                    );
                    self.scene_rem = None;
                    Some(body)
                }
                Kind::Media => self.render_focus_screenshots_strip(
                    ((width / 8.) as usize).clamp(1, 8),
                    window,
                    cx,
                ),
                Kind::Achievements => Some(self.render_bento_achievements(cx)),
                Kind::Extensions => self.section_group(
                    slots
                        .iter_mut()
                        .filter_map(Option::take)
                        .map(|(_, v)| v)
                        .collect(),
                ),
                Kind::Widget => {
                    let kind = item.style.widget.unwrap_or_default();
                    if let Some(ix) = kind.slot() {
                        pinned[ix].take().map(|el| {
                            div()
                                .w_full()
                                .id(format!("scene-widget-{ix}"))
                                .child(el)
                                .into_any_element()
                        })
                    } else {
                        let ix = moved.iter().position(|k| *k == kind);
                        if let Some(done) = ix.and_then(|i| rendered.get_mut(i)) {
                            if std::mem::replace(done, true) {
                                None
                            } else {
                                self.scene_rem = Some(width);
                                let content = match kind {
                                    Widget::DetailsPanel => {
                                        Some(self.render_details_panel(game, cx))
                                    }
                                    Widget::PlayHistory => {
                                        Some(self.render_timeline(game, window, cx))
                                    }
                                    Widget::AboutCard => self.render_about_card(game, window, cx),
                                    _ => self.render_related(game, window, cx),
                                };
                                self.scene_rem = None;
                                content
                            }
                        } else {
                            let custom = if let Some(widget) =
                                scene::mounted(item.id, Some(game), true, cx)
                            {
                                Some(widget)
                            } else if kind == Widget::Playtime {
                                irori_ui::hooks::addons::card(cx).and_then(|f| {
                                    f(
                                        game,
                                        Slot::Game,
                                        (width, item.rect.height.min(8.)),
                                        (false, false),
                                        Some(window),
                                        cx,
                                    )
                                })
                            } else {
                                None
                            };
                            Some(custom.unwrap_or_else(|| self.data_tile(kind, game, cx)))
                        }
                    }
                }
                Kind::Layer
                    if item.style.art.unwrap_or_default()
                        != irori_ui::pack_theme::scenes::Art::None =>
                {
                    irori_ui::pack_theme::studio_art::decoration(item.style, accent, 1.)
                }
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

fn pin_sections<T>(
    slots: &mut [Option<(String, T)>],
    wanted: [bool; 3],
    targets: [Option<&str>; 3],
) -> [Option<T>; 3] {
    let mut pinned = [None, None, None];
    for named in [true, false] {
        for (ix, target) in targets.iter().enumerate() {
            if !wanted[ix] || target.is_some() != named {
                continue;
            }
            let pos = if let Some(id) = target {
                slots
                    .iter()
                    .position(|s| s.as_ref().is_some_and(|(k, _)| k == id))
            } else {
                Some(ix)
            };
            if let Some(entry) = pos.and_then(|i| slots.get_mut(i)) {
                pinned[ix] = entry.take().map(|(_, v)| v);
            }
        }
    }
    pinned
}
#[cfg(test)]
mod provider_tests;
