//! Headless Studio preview geometry, profile projection, recent-project
//! metadata, and responsive sample viewport math.
use crate::PackTarget;
use crate::composition::{PackComposition, PackSlotKind};
use crate::layout::DesktopLayout;

use super::super::{Desktop, Draft, Scope, Screen};
use super::Design;
use super::editing::sample_viewport;

pub type Diagram = Vec<(
    irori_pack_scenes::scenes::Kind,
    irori_pack_scenes::scenes::geometry::Rect,
)>;

pub fn preset_diagram(p: irori_pack_scenes::scenes::Preset) -> Option<Diagram> {
    use irori_pack_scenes::scenes::{Facts, geometry};
    let scene = p
        .scene(irori_pack_scenes::surfaces::Template::Game)
        .prepare("desktop.game")
        .ok()?;
    let viewport = geometry::Viewport::content(1440., 18.);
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

pub fn aspect_label(ratio: f32) -> String {
    [
        (2, 3),
        (3, 4),
        (4, 3),
        (3, 2),
        (1, 1),
        (16, 9),
        (16, 10),
        (21, 9),
        (9, 16),
    ]
    .into_iter()
    .find(|(x, y)| ratio == *x as f32 / *y as f32)
    .map_or_else(|| ratio.to_string(), |(x, y)| format!("{x}:{y}"))
}

pub fn project_profile(
    service: &crate::PacksService,
    look: &irori_settings_schema::settings::ThemeProfile,
    fallback: &Desktop,
    accent_hex: Option<String>,
) -> Design {
    let view = PackComposition::saved(service, &look.slots);
    let mut d = fallback.clone();
    d.density = look.density;
    let desk = view.get(PackSlotKind::Desktop);
    if let Some(m) = desk
        .as_ref()
        .map(|p| &p.manifest)
        .filter(|m| m.id != irori_settings_schema::settings::PackSlotsPrefs::BUILTIN)
    {
        if let Some(seed) = &m.seed {
            d.seed = seed.clone();
        }
        if let Some(config) = &m.desktop {
            let style = DesktopLayout::from_config(config);
            if look.layout.density {
                d.density = style.density.unwrap_or(d.density);
            }
            if look.layout.radius {
                d.radius = style.radius.unwrap_or(d.radius);
            }
            if look.layout.typography {
                d.typography = style.typography.unwrap_or(d.typography);
            }
            if look.layout.game_page {
                d.game_page = style.game_page;
            }
            if look.layout.overlay_style {
                d.overlay = style.overlay;
            }
        }
    } else if let Some(accent) = accent_hex {
        d.seed.accent = accent;
    }
    let mut design = Design::new(Draft {
        name: "Irori".into(),
        scope: Scope::Desktop,
        screen: Screen::new(d.seed.clone()),
        desktop: d,
    });
    if let Some(pack) = desk {
        design
            .scenes_mut()
            .extend(pack.comparison_scenes(PackTarget::Desktop, &look.scenes));
    }
    design
}

#[derive(Clone, Debug)]
pub struct RecentMini {
    pub seed: crate::ThemeSeed,
    pub tiles: usize,
    pub icons: bool,
    pub header: bool,
}

impl RecentMini {
    pub fn from_design(design: &Design) -> Self {
        let lib = design.scenes.get("desktop.library");
        let panel = lib.and_then(|s| s.widgets.as_deref());
        Self {
            seed: design.draft.desktop.seed.clone(),
            tiles: panel.map_or(0, |p| p.tiles.len()),
            icons: panel.is_some_and(|p| {
                p.desk.images.resolve("grid", None, None)
                    == irori_settings_schema::settings::widgets::GameImage::Icon
            }),
            header: lib.is_some_and(|s| s.composition.is_some() || s.cards.is_some()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecentProject {
    pub path: std::path::PathBuf,
    pub view: Option<RecentMini>,
}

pub fn load_recent_projects() -> Vec<RecentProject> {
    super::super::history::recent_projects()
        .into_iter()
        .filter(|p| p.is_absolute() && p.extension().is_some_and(|e| e == "irori-draft"))
        .take(3)
        .map(|path| {
            let view = Design::load(&path, false)
                .ok()
                .as_ref()
                .map(RecentMini::from_design);
            RecentProject { path, view }
        })
        .collect()
}

pub fn store_recent_projects(items: &[RecentProject]) {
    let paths: Vec<_> = items.iter().map(|p| p.path.as_path()).collect();
    super::super::history::remember_projects(&paths);
}

pub fn updated_recent_projects(
    items: &[RecentProject],
    path: &std::path::Path,
    design: &Design,
) -> Vec<RecentProject> {
    std::iter::once(RecentProject {
        path: path.into(),
        view: Some(RecentMini::from_design(design)),
    })
    .chain(items.iter().filter(|p| p.path != path).cloned())
    .take(3)
    .collect()
}

pub fn compute_sample_width(
    width: u16,
    zoom: u16,
    rem: f32,
    variant: Option<&str>,
    is_preview_pane: bool,
    max_width: u16,
) -> u16 {
    let target = sample_viewport(width, zoom, rem);
    if variant == Some("portable") && !is_preview_pane && target.usable_rem() >= 75. {
        (60. * rem * target.zoom).clamp(320., 960.) as u16
    } else if variant == Some("wide") && !is_preview_pane && target.usable_rem() < 75. {
        (80. * rem * target.zoom)
            .ceil()
            .clamp(1280., f32::from(max_width)) as u16
    } else {
        width
    }
}

pub fn build_motion_facts(
    mut facts: irori_pack_scenes::scenes::Facts,
    (width, height): (u16, u16),
    zoom: u16,
    rem: f32,
    surface_id: &str,
    loading: bool,
    event: Option<irori_pack_scenes::scenes::motion::Event>,
) -> irori_pack_scenes::scenes::Facts {
    use irori_pack_scenes::scenes::motion::Event;
    facts.usable_rem = sample_viewport(width, zoom, rem).usable_rem();
    facts.wide = Some(u32::from(width) * 9 >= u32::from(height) * 16);
    if surface_id == "desktop.game" {
        facts.loading = Some(loading);
    }
    if matches!(
        surface_id,
        "desktop.library" | "screen.library" | "screen.home"
    ) && matches!(event, Some(Event::Select | Event::Move))
    {
        facts.focused = Some(true);
        facts.selected = Some(event == Some(Event::Select));
    }
    facts
}
