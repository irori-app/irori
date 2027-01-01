//! One small diagram per stock game layout, measured by the desktop solver.
//! Diagrams are reused while the editor is open. No live editor or saved draft.
use super::*;
use gpui_kit::{Div, ObjectFit, StyledImage as _, img, relative};
use irori_packs::share::studio::preview_math::{Diagram, preset_diagram as diagram};
pub(in super::super) type Diagrams = [std::cell::OnceCell<Option<Diagram>>; 3];

pub(super) fn render(p: Preset, height: f32, cx: &App) -> Div {
    let index = match p {
        Preset::Blank => return looks::thumbnail(p, height, cx),
        Preset::Cinema => 0,
        Preset::Compact => 1,
        Preset::Showcase => 2,
    };
    let fallback = std::cell::OnceCell::new();
    let slot = cx
        .try_global::<art::Samples>()
        .and_then(|s| s.diagrams.get(index))
        .unwrap_or(&fallback);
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
                img(art::source(preview::sample(0).image(kind != Kind::Cover)))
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
                img(art::source(preview::sample(i).image(true)))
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
