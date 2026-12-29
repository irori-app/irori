//! Miniature of the Big Screen hearth. The splash clock owns every frame,
//! including the sword drop. There is no second animation or audio player.

use super::motion::Scene;
use crate::{colors::Colors, nav_sound_synth::SWORD_DRAW_MS};
use gpui_kit::{
    App, Bounds, BoxShadow, Hsla, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window,
    canvas, div, fill, point, px, relative, rems, rgba, size,
};

// Left edge, exclusive right edge, row and RGBA. All twelve sprites are
// immutable and share the existing quad renderer. No per-launch texture cache.
type Run = (u8, u8, u8, u32);
include!(concat!(env!("OUT_DIR"), "/bonfire.rs"));

const LOGS: usize = 0;
const SWORD: usize = 1;
const IGNITE: usize = 2;
const FIRE: usize = 4;

fn sprite(tile: usize) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let step = bounds.size.width / f32::from(SIDE);
            let Some(runs) = FRAMES.get(tile) else { return };
            for &(left, right, row, color) in *runs {
                let origin = bounds.origin + point(step * f32::from(left), step * f32::from(row));
                let rect = Bounds::new(origin, size(step * f32::from(right - left), step));
                window.paint_quad(fill(rect, Hsla::from(rgba(color))));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[derive(Clone, Copy)]
struct Pose {
    tile: usize,
    sword: Option<f32>,
    burning: Option<f32>,
}

impl Pose {
    fn at(scene: Scene) -> Self {
        if scene.fps.is_none() {
            return Self {
                tile: FIRE,
                sword: None,
                burning: None,
            };
        }
        let ms = scene.elapsed.as_millis();
        let Some(since) = ms.checked_sub(SWORD_DRAW_MS as u128) else {
            let fall = ms.saturating_sub(150) as f32 / (SWORD_DRAW_MS - 150) as f32;
            return Self {
                tile: LOGS,
                sword: (fall > 0.).then_some(fall),
                burning: None,
            };
        };
        // Two ignition frames, then the original eight-frame loop at 10 Hz.
        let tile = match since {
            0..105 => IGNITE,
            105..210 => IGNITE + 1,
            _ => FIRE + (((since - 210) / 100) % 8) as usize,
        };
        Self {
            tile,
            sword: None,
            burning: Some(since as f32 * 0.001),
        }
    }
}

#[derive(IntoElement)]
pub(super) struct Bonfire {
    scene: Scene,
    tint: Hsla,
}

impl Bonfire {
    pub(super) fn new(scene: Scene, colors: Colors) -> Self {
        Self {
            scene,
            tint: colors.red.blend(colors.yellow.opacity(0.64)),
        }
    }
}

impl RenderOnce for Bonfire {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pose = Pose::at(self.scene);
        let sword = pose.sword.map(|fall| {
            div()
                .absolute()
                .left_0()
                .top(relative(-0.58 * (1. - fall.powi(3))))
                .size_full()
                .opacity((fall * 3.).min(1.))
                .child(sprite(SWORD))
        });
        let glow = (pose.tile != LOGS).then(|| {
            let pulse = pose.burning.map_or(0., |t| {
                0.34 * (1. - t / 0.24).max(0.) + 0.04 * (t * 7.).sin()
            });
            div()
                .absolute()
                .left(relative(0.23))
                .top(relative(0.36))
                .size(relative(0.54))
                .rounded_full()
                .shadow(vec![BoxShadow {
                    color: self.tint.opacity(0.37 + pulse),
                    offset: Default::default(),
                    blur_radius: window.rem_size() * 0.95,
                    spread_radius: window.rem_size() * 0.28,
                    inset: false,
                }])
        });
        div()
            .relative()
            .flex_shrink_0()
            .size(rems(3.0))
            .children(glow)
            .children(sword)
            .child(sprite(pose.tile))
            .children(pose.burning.map(|t| embers(t, self.tint)))
    }
}

fn embers(t: f32, tint: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = bounds.size.width;
            for (start, x, drift) in [(0., 0.28, -0.13), (0.07, 0.71, 0.12), (0.24, 0.57, 0.15)] {
                if t < start {
                    continue;
                }
                let k = ((t - start) / (0.85 + start)).fract();
                let origin =
                    bounds.origin + point(width * (x + drift * k), width * (0.53 - 0.89 * k));
                let side = (width * (0.062 - 0.031 * k)).max(px(1.));
                window.paint_quad(fill(
                    Bounds::new(origin, size(side, side)),
                    tint.opacity((k * std::f32::consts::PI).sin()),
                ));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[cfg(test)]
mod tests;
