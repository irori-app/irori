//! Resolve geometry in the target viewport, independently of the space
//! allocated to the inspector. Only fictional cover art is scaled to fit.
use super::*;
use irori_packs::{share::Draft, surfaces::Template};
use irori_ui::pack_theme::cards::{CardRow, DesktopCards, ScreenCards, density};
use scenes::geometry::{Placed, Plan};

/// Incremental width changes keep the selected display's aspect ratio.
pub(super) fn height(width: u16, preset: Option<u16>) -> u16 {
    let (x, y) = match preset.unwrap_or(width) {
        2520 => (21, 9),
        2560 => (32, 9),
        0..=1280 => (16, 10),
        _ => (16, 9),
    };
    ((u32::from(width) * y + x / 2) / x) as u16
}

pub(super) fn viewport(width: u16, zoom: u16, rem: f32) -> Viewport {
    let mut viewport = Viewport::content(f32::from(width), rem);
    viewport.zoom = f32::from(zoom) / 100.;
    viewport
}

impl Workspace {
    pub(super) fn sample_size(&self, width: u16, rem: f32) -> (u16, u16) {
        let sample_width = self.sample_width(width, rem);
        let preset = if sample_width == width {
            self.preset_width
        } else {
            None
        };
        (sample_width, height(sample_width, preset))
    }

    /// Edit portable overrides against a narrow sample. Never replace the
    /// author's display preset, including when comparing real breakpoints.
    pub(super) fn motion_facts(
        &self,
        width: u16,
        height: u16,
        rem: f32,
        event: Option<Event>,
    ) -> Facts {
        let mut facts = self.facts();
        facts.usable_rem = viewport(width, self.zoom, rem).usable_rem();
        facts.wide = Some(u32::from(width) * 9 >= u32::from(height) * 16);
        let id = self.surface.map(|s| s.id).unwrap_or_default();
        if id == "desktop.game" {
            facts.loading = Some(self.sample == Sample::Loading);
        }
        if matches!(id, "desktop.library" | "screen.library" | "screen.home")
            && matches!(event, Some(Event::Select | Event::Move))
        {
            facts.focused = Some(true);
            facts.selected = Some(event == Some(Event::Select));
        }
        facts
    }
    pub(super) fn sample_width(&self, width: u16, rem: f32) -> u16 {
        let target = viewport(width, self.zoom, rem);
        if self.variant.as_deref() == Some("portable")
            && self.pane != Pane::Preview
            && target.usable_rem() >= 75.
        {
            // 960×600 at 16px. At smaller zoom, keep the same 60 rem canvas.
            (60. * rem * target.zoom).clamp(320., 960.) as u16
        } else if self.variant.as_deref() == Some("wide")
            && self.pane != Pane::Preview
            && target.usable_rem() < 75.
        {
            (80. * rem * target.zoom)
                .ceil()
                .clamp(1280., f32::from(width::MAX)) as u16
        } else {
            width
        }
    }
}

/// Size the desktop card and list samples using the same measurements as the
/// virtual list. A profile override must affect both sides of Compare.
pub(super) fn resolve<'a>(
    prepared: &'a scenes::Prepared,
    viewport: Viewport,
    facts: scenes::Facts,
    choices: &geometry::Choices,
    draft: &Draft,
    cx: &App,
) -> Option<Plan<'a>> {
    let options = choices.display.unwrap_or(prepared.options);
    let desktop = options.caption.is_some() || options.row_size.is_some();
    let density = options
        .density_gap()
        .or_else(|| {
            prepared
                .root
                .as_ref()?
                .responsive(facts, choices.selected.as_deref())
                .map(|r| r.0)?
                .gap
        })
        .map(density)
        .unwrap_or(draft.desktop.density);
    let mut plan = geometry::resolve(prepared, viewport, facts, choices, |kind, width| {
        if prepared.template == Template::Dashboard && kind == Kind::Rows {
            return 8.;
        }
        if desktop
            && kind == Kind::Cards
            && let Some(callback) = cx.try_global::<DesktopCards>()
            && let Some(models) = cx.try_global::<irori_ui::Models>()
            && let Some(row) = (callback.0)(
                density,
                viewport.usable_rem(),
                &models.settings.read(cx).app.ui,
            )
        {
            let labels = options
                .caption
                .map(scenes::cards::caption_rem)
                .unwrap_or_default();
            let list = options
                .row_size
                .map(|s| scenes::cards::list_row_rem(s, density))
                .unwrap_or_default();
            return 2. + row.height + labels + list;
        }
        geometry::intrinsic(kind, width)
    })?;
    if plan.display.filter_label.is_some() {
        plan.display.filter_label = Some(plan.display.filter_text(viewport.usable_rem()));
    }
    if desktop {
        plan.display.density = Some(density);
        plan.display.details = Some(plan.nodes.iter().any(|p| p.kind == Kind::Information));
    }
    Some(plan)
}

pub(super) fn row(
    surface: Surface,
    draft: &Draft,
    plan: &Plan<'_>,
    viewport: Viewport,
    target_height: u16,
    cx: &App,
) -> Option<CardRow> {
    let template = surface.template()?;
    if !matches!(template, Template::Home | Template::Library) {
        return None;
    }
    let width = viewport.usable_rem();
    match scenes::target(surface.id) {
        PackTarget::Bigpicture => {
            let height = f32::from(target_height) / (viewport.rem_px * viewport.zoom);
            let measure = cx.try_global::<ScreenCards>()?;
            (measure.0)(&draft.screen.covers, template, plan, width, height)
        }
        PackTarget::Desktop => {
            let measure = cx.try_global::<DesktopCards>()?;
            let prefs = &cx
                .try_global::<irori_ui::Models>()?
                .settings
                .read(cx)
                .app
                .ui;
            let density = plan
                .nodes
                .first()
                .and_then(|p| p.style.gap)
                .map(density)
                .unwrap_or(draft.desktop.density);
            (measure.0)(density, width, prefs)
        }
    }
}

pub(super) fn has_cards(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Cards
            | Kind::ContinuePlaying
            | Kind::Installed
            | Kind::Collections
            | Kind::Extensions
    )
}

/// A controller has a single target. Prefer the selected block, then
/// follow the actual resolved order when a group or hidden node is selected.
pub(super) fn focused<'a>(plan: &Plan<'a>, ws: &Workspace) -> Option<&'a str> {
    if ws.sample != Sample::Focus {
        return None;
    }
    plan.nodes
        .iter()
        .filter(|p| p.kind.interactive())
        .min_by_key(|p| p.id != ws.selected)
        .map(|p| p.id)
}

/// Keep structural controls selectable, but never invent a selected game's
/// artwork, score or actions in a loading, failed or empty data set.
pub(super) fn status(kind: Kind, sample: Sample) -> Option<SharedString> {
    if matches!(
        kind,
        Kind::Links | Kind::Shortcuts | Kind::Filters | Kind::Groups | Kind::Rows | Kind::Layer
    ) {
        return None;
    }
    match sample {
        Sample::Empty | Sample::Loading | Sample::Error
            if matches!(kind, Kind::Information | Kind::Badges) =>
        {
            Some(super::commands::label(kind))
        }
        Sample::Missing if kind == Kind::Badges => Some(super::commands::label(kind)),
        Sample::Error => Some(t("bigpicture.status.error")),
        Sample::Loading => Some(t("addons.scene.loading")),
        Sample::Empty => Some(if has_cards(kind) {
            t("bigpicture.library.empty")
        } else {
            super::commands::label(kind)
        }),
        _ => None,
    }
}

pub(super) fn covers(
    block: &Placed<'_>,
    ws: &Workspace,
    (row, focused): (CardRow, bool),
    scale: f32,
    art: fn(f32, usize) -> gpui_kit::Div,
    display: scenes::Options,
) -> AnyElement {
    use irori_core::settings::CoverCaption;
    let inset = block.style.inset.unwrap_or_default();
    let space = (block.rect.width - inset * 2.).max(0.);
    let full = display.caption == Some(CoverCaption::Full) && display.details != Some(false);
    let caption = matches!(
        display.caption,
        Some(CoverCaption::Full | CoverCaption::Title)
    );
    let text_h = display
        .caption
        .map(scenes::cards::caption_rem)
        .unwrap_or_default();
    let mut strip = div()
        .relative()
        .w_full()
        .h(rems((row.height + text_h) * scale))
        .overflow_hidden();
    if let Some(depth) = display.carousel_depth {
        for i in [0usize, 10, 1, 9, 2, 8, 3, 7, 4, 6, 5] {
            let [x, y, zoom, opacity] =
                scenes::cards::orbit(i as f32 - 5., space, row.height, row.height, depth);
            let width = row.width * zoom;
            let height = row.height * zoom;
            let mut cover = if ws.sample == Sample::Missing {
                div().child(format!("{:02}", i + 1))
            } else {
                ws.local
                    .picture((i + 6) % 11, false, height * scale)
                    .unwrap_or_else(|| art(height * scale, i % 3))
            };
            if i == 5 && focused {
                cover = cover.border_2().border_color(gpui_kit::rgb(0xfff3dc));
            }
            strip = strip.child(
                cover
                    .absolute()
                    .left(rems((x - width * 0.5) * scale))
                    .top(rems((y - height * 0.5) * scale))
                    .opacity(opacity)
                    .w(rems(width * scale))
                    .h(rems(height * scale))
                    .debug_selector(move || format!("studio-cover-{i}")),
            );
        }
        return strip.into_any_element();
    }
    for (i, x) in row.positions(space, inset).enumerate() {
        let mut cover = if ws.sample == Sample::Missing {
            div()
                .bg(gpui_kit::rgb(0x435064))
                .text_color(gpui_kit::rgb(0xffffff))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .child(format!("{:02}", i + 1))
        } else {
            ws.local
                .picture(i, false, row.height * scale)
                .unwrap_or_else(|| art(row.height * scale, i % 3))
        };
        if i == 0 && focused {
            cover = cover.border_2().border_color(gpui_kit::rgb(0xfff3dc));
        }
        let caption_hover = display.caption == Some(CoverCaption::Hover) && focused && i == 0;
        if caption || caption_hover {
            let label = div()
                .absolute()
                .left(rems(x * scale))
                .top(rems(
                    (row.height - if caption_hover { 1.4 } else { 0. }) * scale,
                ))
                .w(rems(row.width * scale))
                .overflow_hidden()
                .text_size(rems(0.92 * scale))
                .line_height(rems(1.25 * scale))
                .when(caption_hover, |el| {
                    el.bg(gpui_kit::rgb(0x161420))
                        .text_color(gpui_kit::rgb(0xffffff))
                })
                .child(
                    div()
                        .truncate()
                        .child(ws.local.title(i, preview::sample(i).title)),
                )
                .when(full && ws.local.game(0).is_none(), |el| {
                    el.child(div().truncate().child("12 h · 34 min"))
                });
            if caption_hover {
                cover = cover.relative().child(label.left_0());
            } else {
                strip = strip.child(label);
            }
        }
        strip = strip.child(
            cover
                .absolute()
                .left(rems(x * scale))
                .top_0()
                .h(rems(row.height * scale))
                .w(rems(row.width * scale))
                .debug_selector(move || format!("studio-cover-{i}")),
        );
    }
    if let Some(size) = display.row_size {
        use irori_core::settings::ListRowSize;
        let height = scenes::cards::list_row_rem(size, display.density.unwrap_or_default()) * scale;
        return v_flex()
            .w_full()
            .child(strip)
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .items_center()
                    .overflow_hidden()
                    .h(rems(height))
                    .debug_selector(|| "studio-list-sample".to_string())
                    .child(
                        ws.local
                            .picture(0, false, height * 0.85)
                            .unwrap_or_else(|| art(height * 0.85, 0))
                            .w(rems(height * 0.68)),
                    )
                    .child(
                        v_flex()
                            .child(ws.local.title(0, preview::sample(0).title))
                            .when(
                                ws.local.game(0).is_none()
                                    && size != ListRowSize::Compact
                                    && display.details == Some(true),
                                |d| d.child("Orion · 2026"),
                            ),
                    ),
            )
            .into_any_element();
    }
    strip.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_data_preserves_the_control_labels() {
        for sample in [Sample::Loading, Sample::Error, Sample::Empty] {
            for kind in [
                Kind::Filters,
                Kind::Links,
                Kind::Shortcuts,
                Kind::Groups,
                Kind::Rows,
            ] {
                assert!(status(kind, sample).is_none());
            }
        }
    }

    #[test]
    fn focus_uses_one_visible_interactive_block_in_resolved_order() {
        let doc = Preset::Compact
            .scene(Template::Home)
            .prepare("screen.home")
            .unwrap();
        let mut ws = Workspace::default();
        let plan = geometry::resolve(
            &doc,
            viewport(1280, 100, 16.),
            ws.facts(),
            &Default::default(),
            geometry::intrinsic,
        )
        .unwrap();
        assert_eq!(focused(&plan, &ws), None);
        ws.sample = Sample::Focus;
        let mut nodes = plan.nodes.iter().filter(|p| p.kind.interactive());
        let first = nodes.next().unwrap().id;
        let second = nodes.next().unwrap().id;
        assert_eq!(focused(&plan, &ws), Some(first));
        ws.selected = second.to_owned();
        assert_eq!(focused(&plan, &ws), Some(second));
        ws.selected = "absent".to_owned();
        assert_eq!(focused(&plan, &ws), Some(first));
    }

    #[test]
    fn portable_editing_narrows_only_wide_samples_and_preserves_preview_settings() {
        let mut ws = Workspace {
            zoom: 100,
            variant: Some("portable".into()),
            ..Default::default()
        };
        ws.preset_width = Some(2560);
        assert_eq!(ws.sample_size(1280, 16.), (960, 600));
        assert_eq!(ws.sample_width(1200, 16.), 960);
        assert_eq!(ws.sample_width(1199, 16.), 1199);
        assert_eq!(ws.sample_width(1280, 18.), 1280);
        ws.zoom = 75;
        assert_eq!(ws.sample_width(1920, 16.), 720);
        ws.pane = Pane::Preview;
        assert_eq!(ws.sample_size(1920, 16.), (1920, 540));
        ws.pane = Pane::Design;
        ws.variant = None;
        assert_eq!(ws.sample_width(1920, 16.), 1920);
    }

    #[test]
    fn target_width_uses_one_zoom_and_an_exclusive_portable_breakpoint() {
        let portable = Conditions {
            below_rem: Some(75),
            ..Default::default()
        };
        for (px, rem, zoom, expected) in [
            (1199, 16., 100, true),
            (1200, 16., 100, false),
            (1201, 16., 100, false),
            (1280, 16., 100, false),
            (1280, 18., 100, true),
            (1280, 16., 150, true),
        ] {
            let facts = Facts {
                usable_rem: viewport(px, zoom, rem).usable_rem(),
                ..Default::default()
            };
            assert_eq!(portable.matches(facts), expected);
        }
        assert_eq!(height(1280, None), 800);
        assert_eq!(height(2520, None), 1080);
        assert_eq!(height(2560, None), 720);
        assert_eq!(height(2576, Some(2560)), 725);
        assert_eq!(height(1296, Some(1280)), 810);
        assert_eq!(height(2560, Some(1920)), 1440);
    }
}
