//! One small diagram per stock game layout, measured by the desktop solver.
//! The normal art cache supplies the images. No live editor or saved draft.
use super::*;
use gpui_kit::{Div, ObjectFit, StyledImage as _, img, relative};
use std::sync::OnceLock;
type Diagram = Vec<(Kind, geometry::Rect)>;

fn diagram(p: Preset) -> Option<Diagram> {
    let scene = p
        .scene(irori_packs::surfaces::Template::Game)
        .prepare("desktop.game")
        .ok()?;
    let viewport = Viewport::content(1440., 18.);
    let facts = Facts {
        installed: true,
        provider: true,
        media: true,
        ..Default::default()
    };
    let plan = geometry::resolve(
        &scene,
        viewport,
        facts,
        &Default::default(),
        geometry::intrinsic,
    )?;
    let w = viewport.usable_rem();
    let h = plan.height.max(1.);
    Some(
        plan.nodes
            .iter()
            .filter(|n| !n.kind.container())
            .map(|n| {
                let r = n.rect;
                (
                    n.kind,
                    geometry::Rect {
                        x: r.x / w,
                        y: r.y / h,
                        width: r.width / w,
                        height: r.height / h,
                    },
                )
            })
            .collect(),
    )
}

pub(super) fn render(p: Preset, height: f32, cx: &App) -> Div {
    static CINEMA: OnceLock<Option<Diagram>> = OnceLock::new();
    static COMPACT: OnceLock<Option<Diagram>> = OnceLock::new();
    static SHOWCASE: OnceLock<Option<Diagram>> = OnceLock::new();
    let slot = match p {
        Preset::Blank => return looks::thumbnail(p, height, cx),
        Preset::Cinema => &CINEMA,
        Preset::Compact => &COMPACT,
        Preset::Showcase => &SHOWCASE,
    };
    let Some(nodes) = slot.get_or_init(|| diagram(p)) else {
        return looks::thumbnail(p, height, cx);
    };
    let theme = cx.theme();
    let mut stage = div()
        .relative()
        .w_full()
        .h(rems(height))
        .rounded_md()
        .overflow_hidden()
        .bg(theme.background)
        .debug_selector(move || format!("studio-layout-{p:?}"));
    for &(kind, r) in nodes {
        let rect = div()
            .absolute()
            .left(relative(r.x))
            .top(relative(r.y))
            .w(relative(r.width))
            .h(relative(r.height))
            .rounded_sm()
            .overflow_hidden();
        let block = match kind {
            Kind::Hero | Kind::Artwork | Kind::Banner | Kind::Cover => rect.child(
                img(preview::sample(0).image(kind != Kind::Cover))
                    .object_fit(ObjectFit::Cover)
                    .size_full(),
            ),
            Kind::Title => rect
                .flex()
                .items_center()
                .pl_1()
                .bg(theme.background.opacity(0.72))
                .child(
                    div()
                        .bg(theme.foreground)
                        .w(relative(0.39))
                        .h(relative(0.36))
                        .rounded_sm(),
                ),
            Kind::Actions => rect.bg(theme.primary),
            Kind::Information => rect.flex().gap_1().p_1().children([0.56, 0.38].map(|w| {
                v_flex()
                    .gap_1()
                    .w(relative(w))
                    .children([1., 0.8, 0.53].map(|f| {
                        div()
                            .w(relative(f))
                            .h(rems(0.25))
                            .bg(theme.muted_foreground.opacity(0.65))
                            .rounded_sm()
                    }))
            })),
            Kind::Media => rect.flex().gap_1().children((0..3).map(|i| {
                img(preview::sample(i).image(true))
                    .object_fit(ObjectFit::Cover)
                    .h_full()
                    .w(relative(0.32))
            })),
            _ => rect.bg(theme.muted_foreground.opacity(0.21)),
        };
        stage = stage.child(block);
    }
    stage
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_game_posters_follow_the_preset_geometry() {
        let diagrams =
            [Preset::Cinema, Preset::Compact, Preset::Showcase].map(|p| diagram(p).unwrap());
        for d in &diagrams {
            assert!(d.iter().any(|(k, _)| *k == Kind::Title));
            assert!(
                d.iter()
                    .any(|(k, _)| matches!(k, Kind::Banner | Kind::Cover))
            );
            assert!(
                d.iter().all(|(_, r)| r.x.is_finite()
                    && r.y.is_finite()
                    && r.height > 0.
                    && r.width > 0.)
            );
        }
        assert_ne!(diagrams[0], diagrams[1]);
        assert_ne!(diagrams[1], diagrams[2]);
    }
}
