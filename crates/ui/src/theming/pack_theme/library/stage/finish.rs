//! Material recipes use theme pigments and respect accessibility overrides.
use super::*;
use irori_settings_schema::settings::widgets::{Material as M, PaneFinish};
pub(super) fn paint(mut d: Div, f: PaneFinish, cx: &App) -> Div {
    let t = cx.theme();
    if crate::theme::system_contrast(cx) {
        return d.bg(t.background).border_1().border_color(t.foreground);
    }
    let solid = crate::theme::reduce_transparency(cx);
    let alpha = if solid || f.material == M::Solid {
        1.
    } else {
        f32::from(f.opacity) / 100.
    };
    let fill = if f.accent { t.primary } else { t.secondary };
    let edge = crate::surface::specular_color(cx);
    let stop = gpui_kit::linear_color_stop;
    let gradient = |a, b| gpui_kit::linear_gradient(f32::from(f.angle), stop(a, 0.), stop(b, 1.));
    d = match f.material {
        M::Frost | M::Acrylic if !solid => d
            .child(
                crate::surface::glass_panel(gpui_kit::px(0.), cx)
                    .absolute()
                    .inset_0()
                    .opacity(alpha),
            )
            .bg(if f.material == M::Frost {
                fill.opacity(alpha)
            } else {
                t.primary.opacity(alpha * 0.25)
            }),
        M::Glass if !solid => d.bg(gradient(
            t.background.opacity(alpha),
            fill.opacity(alpha * 0.4),
        )),
        M::Metal => d.bg(gradient(
            t.muted_foreground.opacity(alpha),
            t.secondary.opacity(alpha),
        )),
        M::Gradient | M::Custom => d.bg(gradient(
            t.primary.opacity(alpha),
            t.secondary.opacity(alpha),
        )),
        _ => d.bg(fill.opacity(alpha)),
    };
    let [a, b, c, e] = f.corners.map(|v| rems(f32::from(v) * 0.25));
    if f.material != M::Pixel {
        d = d.rounded_tl(a).rounded_tr(b).rounded_br(c).rounded_bl(e);
    }
    if f.border {
        d = d.border_1().border_color(if f.material == M::Pixel {
            t.foreground
        } else {
            edge
        });
    }
    if f.depth > 0 {
        let mut shadows = crate::surface::elevation_shadow(cx);
        for (i, s) in shadows.iter_mut().enumerate() {
            let scale = f32::from(f.depth) * 0.25;
            s.blur_radius *= scale;
            s.offset.y *= scale;
            s.inset = f.inner;
            if f.material == M::Raised {
                if i == 1 {
                    s.color = edge;
                    s.offset.y = -s.offset.y;
                }
                s.offset.x = s.offset.y;
            }
            if f.material == M::Pixel {
                s.blur_radius = gpui_kit::px(0.);
            }
        }
        d = d.shadow(shadows);
    }
    d.p(rems(f32::from(f.inset) * 0.25))
}
