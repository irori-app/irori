//! Read-only projection of two local looks. No project, file handles, pack
//! paths, external actions or editor history are exposed to the profile dialog.
use super::*;
use crate::host::settings::{SceneChoices, ThemeProfile};
use irori_packs::share::studio::preview_math::project_profile;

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
            let accent = crate::palette::parse_seed_hex(&look.accent)
                .map(|c| format!("#{}", hsla_to_hex6(c)));
            let mut d = project_profile(&b.packs, look, base, accent);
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

pub(crate) fn fallback_view(cx: &mut App) -> gpui_kit::AnyView {
    struct Empty;
    impl Render for Empty {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }
    cx.new(|_| Empty).into()
}
