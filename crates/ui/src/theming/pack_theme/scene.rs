//! The same responsive flow for native blocks and Studio samples. Decoration
//! stays behind a single foreground group. Native blocks can grow with text.
#[cfg(any(test, debug_assertions))]
use gpui_kit::InteractiveElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, Hsla, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, rems,
};
use irori_packs::scenes::{
    Kind,
    geometry::{GameFlow, Placed, Plan},
    motion::{Frame, Playback, Safety, layout::LayoutMotion},
};
use irori_ui_kit::layout_rows::{self, Slot};
use irori_ui_kit::paint_layer::PaintLayer;
use std::time::Duration;

pub fn safety(window: &Window, cx: &App) -> Safety {
    Safety {
        reduced: cx.reduce_motion()
            || (cx.has_global::<crate::Models>() && crate::style::reduce_motion(cx)),
        opaque: crate::theme::reduce_transparency(cx),
        high_contrast: crate::theme::system_contrast(cx),
        hidden: !window.is_visible(),
        ..Default::default()
    }
}

/// No frame subscription is created when the effect resolves immediately.
/// The parent owns the hit target at its final size throughout the transition.
pub fn animate(
    content: AnyElement,
    id: impl Into<ElementId>,
    playback: Option<Playback>,
    accent: Hsla,
    interactive: bool,
) -> AnyElement {
    let Some(playback) = playback else {
        return content;
    };
    let ms = playback.total_ms();
    let animation = Animation::new(Duration::from_millis(u64::from(ms)));
    let base = div().relative().min_w_0().w_full().child(content);
    let id = id.into();
    #[cfg(any(test, debug_assertions))]
    let base = {
        let tag = id.clone();
        base.debug_selector(move || format!("scene-playing-{tag}"))
    };
    PaintLayer::new(base.into_any_element())
        .with_animation(id, animation, move |el, t| {
            let f = playback.sample((t * f32::from(ms)).round() as u64);
            project(
                el,
                if interactive { f.for_control() } else { f },
                accent,
                1.,
            )
        })
        .into_any_element()
}

/// Apply the sampled visual displacement in logical rem. The editor scales
/// the finished frame, the native host uses 1. Controls project their frame
/// to tint before reaching this function, keeping live hit targets stationary.
pub(crate) fn apply_frame(el: Div, f: Frame, accent: Hsla, scale: f32) -> AnyElement {
    project(PaintLayer::new(el.into_any_element()), f, accent, scale).into_any_element()
}

fn project(mut layer: PaintLayer, f: Frame, accent: Hsla, scale: f32) -> PaintLayer {
    layer.shift_rem = (f.x_rem * scale, f.y_rem * scale);
    layer.zoom = f.scale;
    layer.opacity = f.opacity;
    layer.tint = (f.tint > 0.).then(|| accent.opacity(f.tint));
    layer
}

/// Render the live page on demand. The route owns all motion state.
pub fn draw_game<V: 'static>(
    flow: &GameFlow<'_>,
    motion: &mut LayoutMotion,
    window: &mut Window,
    cx: &mut gpui_kit::Context<V>,
    mut block: impl FnMut(&Placed<'_>, &mut Window, &mut gpui_kit::Context<V>) -> AnyElement,
) -> AnyElement {
    let accent = cx.theme().primary;
    let mut pass = motion.begin(flow, safety(window, cx));
    let mut playing = false;
    let content = draw(
        &flow.plan,
        1.,
        |item| block(item, window, cx),
        |item, child| {
            let child = super::studio_art::finish(child, item.style, accent, 1.);
            let Some(frame) = pass.as_mut().and_then(|pass| pass.sample(flow, item)) else {
                return child;
            };
            playing = true;
            let wrapper = div().relative().min_w_0().w_full().child(child);
            #[cfg(any(test, debug_assertions))]
            let wrapper = {
                let id = item.id.to_owned();
                wrapper.debug_selector(move || format!("game-moving-{id}"))
            };
            apply_frame(wrapper, frame, accent, 1.)
        },
    );
    if playing {
        window.request_animation_frame();
    }
    content
}

pub(crate) fn draw(
    plan: &Plan<'_>,
    scale: f32,
    mut block: impl FnMut(&Placed<'_>) -> AnyElement,
    mut decorate: impl FnMut(&Placed<'_>, AnyElement) -> AnyElement,
) -> AnyElement {
    fn build(
        plan: &Plan<'_>,
        item: &Placed<'_>,
        scale: f32,
        block: &mut impl FnMut(&Placed<'_>) -> AnyElement,
        decorate: &mut impl FnMut(&Placed<'_>, AnyElement) -> AnyElement,
    ) -> AnyElement {
        let gap = item.style.gap.unwrap_or(0.75);
        let inset = plan.inset(item.kind, item.style);
        let vertical = plan.vertical_inset(item, inset);
        let mut body = layout_rows::frame(item.id, gap, inset, vertical, scale);
        if !item.kind.container() {
            let child = block(item);
            if item.kind.decoration() || item.kind == Kind::Cover {
                body = body.h(rems(item.rect.height * scale)).overflow_hidden();
            } else {
                body = body.min_h(rems(item.rect.height * scale));
            }
            return decorate(item, body.child(child).into_any_element());
        }
        let children = plan
            .nodes
            .iter()
            .filter(|c| c.parent == Some(item.id))
            .map(|child| {
                let rect = child.rect;
                let position = (rect.x - item.rect.x, rect.y - item.rect.y, rect.width);
                let absolute = item.kind == Kind::Stack && child.kind.decoration();
                (
                    position,
                    absolute,
                    child.cell.map(|c| Slot {
                        columns: c.columns,
                        cols: c.column..c.column + c.span,
                        rows: c.row..c.row + c.rows,
                        inset: c.inset_x,
                    }),
                    build(plan, child, scale, block, decorate),
                )
            });
        body = layout_rows::arrange(body, children, inset, gap, scale, item.kind == Kind::Stack);
        if matches!(item.kind, Kind::Stack | Kind::Grid)
            || item.style.height.is_some()
            || item.style.aspect.is_some()
        {
            body = body.min_h(rems(item.rect.height * scale));
        }
        decorate(item, body.into_any_element())
    }
    match plan.nodes.first() {
        Some(root) => div()
            .min_w_0()
            .w(rems(root.rect.width * scale))
            .ml(rems(root.rect.x * scale))
            .child(build(plan, root, scale, &mut block, &mut decorate))
            .into_any_element(),
        None => div().into_any_element(),
    }
}

/// A borrowed request for a small host region. It is cheap to check for
/// absence even on scrolling surfaces. Safe mode never exposes a pack.
pub fn desktop<'a>(
    id: &str,
    cx: &'a App,
) -> Option<(
    &'a super::scenes::Prepared,
    &'a irori_settings_schema::settings::SceneChoice,
)> {
    let prefs = &cx.try_global::<crate::Models>()?.settings.read(cx).app.ui;
    let choice = prefs.scenes.get(id)?;
    if !(choice.layout || choice.motion) || crate::backend(cx).boot_guard.is_suppressed() {
        return None;
    }
    let scene = super::media::selected(prefs, cx)?.scenes.0.get(id)?;
    Some((scene, choice))
}

type PackOptions = std::sync::Arc<std::collections::BTreeMap<String, serde_json::Value>>;

/// Resolve an active desktop `composition.version: 2` scene paired with the
/// pack's pre-resolved author options (loaded off-thread into `PreparedPack`).
pub(crate) fn desktop_v2(
    id: &str,
    cx: &App,
) -> Option<(
    std::sync::Arc<super::scenes::v2::PreparedV2>,
    Option<PackOptions>,
)> {
    let prefs = &cx.try_global::<crate::Models>()?.settings.read(cx).app.ui;
    let choice = prefs.scenes.get(id)?;
    if !choice.layout || crate::backend(cx).boot_guard.is_suppressed() {
        return None;
    }
    let pack = super::media::selected(prefs, cx)?;
    let v2 = pack.scenes.0.get(id)?.v2.clone()?;
    Some((v2, pack.options.clone()))
}

pub(crate) fn shared_duration(window: &Window, cx: &App) -> Option<u16> {
    let (scene, choice) = desktop("desktop.game", cx)?;
    scene.shared_duration(choice, safety(window, cx))
}

pub fn facts(window: &Window) -> super::scenes::Facts {
    let size = crate::style::visible_size(window);
    super::scenes::Facts::viewport(size.width, size.height, window.rem_size())
}

pub fn effect(
    id: &str,
    kind: Kind,
    event: super::scenes::motion::Event,
    window: &Window,
    cx: &App,
) -> Option<Playback> {
    let (prepared, choice) = desktop(id, cx)?;
    prepared.playback(choice, Some(kind), event, facts(window), safety(window, cx))
}

/// The player and the Studio supply the same small set of display values.
pub fn badge(
    kind: Option<super::scenes::Badge>,
    caption: gpui_kit::SharedString,
    title: &str,
    installed: bool,
    progress: Option<(usize, Option<usize>)>,
) -> irori_ui_kit::components::scene_badge::Badge {
    use super::scenes::Badge::*;
    use crate::i18n::t;
    use gpui_kit::assets::IconName as I;
    use irori_ui_kit::components::scene_badge::Badge;
    let (icon, text) = match kind.unwrap_or_default() {
        Caption => (None, caption),
        Star => (Some(I::Star), caption),
        Title => (Some(I::Gamepad2), title.to_owned().into()),
        Installation => {
            let (icon, key) = if installed {
                (I::Check, "ui.studio.installed")
            } else {
                (I::Download, "game.hero.not_installed")
            };
            (Some(icon), t(key))
        }
        Achievements => return Badge::progress(progress, t("game.achievements.unlocked")),
    };
    Badge {
        icon,
        text,
        fraction: None,
    }
}

#[cfg(test)]
mod tests;

mod dashboard;
pub(crate) use dashboard::clear_dashboard_cache;
pub use dashboard::{dashboard, dashboard_revision, mounted};

/// Theme motion needs its own consent. Personal dashboards only use local preferences.
pub fn stage_motion(window: &Window, cx: &App) -> bool {
    if safety(window, cx).immediate() {
        return false;
    }
    if let Some((_, p)) = desktop("desktop.library", cx)
        && p.layout
    {
        return p.motion;
    }
    true
}
