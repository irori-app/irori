//! Read-only projection of two local looks. No project, file handles, pack
//! paths, external actions or editor history are exposed to the profile dialog.
use super::*;
use crate::host::settings::{SceneChoices, ThemeProfile};
use irori_packs::{
    PackTarget, PacksService,
    composition::{PackComposition, PackSlotKind},
    layout::DesktopLayout,
    share::Screen,
};

pub struct Pair {
    designs: [Design; 2],
    choices: [SceneChoices; 2],
}

pub fn prepare(
    before: ThemeProfile,
    after: ThemeProfile,
    cx: &App,
) -> impl FnOnce() -> Result<Pair> + Send + use<> {
    let fallback = desktop(cx);
    let contrast = crate::host::theme::system_contrast(cx);
    let mut proposed = fallback.clone();
    if !contrast {
        use crate::host::settings::ThemePreference;
        let dark = match after.theme {
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
            ThemePreference::System => cx.theme().is_dark(),
        };
        let variant = if after.theme_name.is_empty() {
            None
        } else {
            crate::host::theme::theme_families(cx)
                .into_iter()
                .flat_map(|f| f.variants)
                .find(|v| v.name.as_ref() == after.theme_name.as_str())
        }
        .unwrap_or_else(|| crate::host::theme::default_theme_swatch(dark, cx));
        let hex = |color| format!("#{}", hsla_to_hex6(color));
        proposed.seed.mode = if variant.dark {
            ThemeModePref::Dark
        } else {
            ThemeModePref::Light
        };
        proposed.seed.background = hex(variant.background);
        proposed.seed.surface = hex(variant.secondary);
        proposed.seed.accent = hex(variant.primary);
        if variant.dark != cx.theme().is_dark() {
            proposed.seed.foreground = if variant.dark { "#f7f7f7" } else { "#171717" }.into();
        }
    }
    let b = backend(cx);
    move || {
        let revision = b.packs.composition_revision();
        let designs = [(&before, &fallback), (&after, &proposed)].map(|(look, base)| {
            let mut d = project(&b.packs, look, base);
            if contrast {
                d.draft.desktop.seed = fallback.seed.clone();
                d.draft.screen.seed = fallback.seed.clone();
            }
            d
        });
        anyhow::ensure!(
            b.packs.composition_revision() == revision,
            "appearance changed during comparison"
        );
        Ok(Pair {
            designs,
            choices: [before.scenes, after.scenes],
        })
    }
}

fn project(service: &PacksService, look: &ThemeProfile, fallback: &Desktop) -> Design {
    let view = PackComposition::saved(service, &look.slots);
    let mut d = fallback.clone();
    d.density = look.density;
    let desk = view.get(PackSlotKind::Desktop);
    if let Some(m) = desk
        .as_ref()
        .map(|p| &p.manifest)
        .filter(|m| m.id != crate::host::settings::PackSlotsPrefs::BUILTIN)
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
    } else if let Some(color) = crate::palette::parse_seed_hex(&look.accent) {
        d.seed.accent = format!("#{}", hsla_to_hex6(color));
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

pub fn mount(pair: Pair, w: &mut Window, cx: &mut App) -> Entity<Sheet> {
    let [before, after] = pair.designs;
    let view = sheet(before, None, true, w, cx);
    view.update(cx, |ed, cx| {
        ed.comparing = Some(pair.choices);
        ed.session.change(move |d| *d = after);
        ed.start_pair(w, cx);
        cx.notify();
    });
    view
}
