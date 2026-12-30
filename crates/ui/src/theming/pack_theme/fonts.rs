//! Desktop and Big Screen share a single GPUI font registry and memory limit.
use super::PreparedPack;
use gpui_kit::{App, Global, SharedString};
use irori_packs::{
    FontSessionBudget,
    typeface::{Request, Status},
};
use irori_settings_schema::UiPrefs;

#[derive(Default)]
struct Fonts {
    budget: FontSessionBudget,
    installed: Option<Vec<String>>,
    surfaces: [Option<(String, bool, Status)>; 2],
}
impl Global for Fonts {}

pub fn apply(pack: Option<&PreparedPack>, tv: bool, cx: &mut App) {
    let text = cx.text_system().clone();
    if pack.is_some_and(|p| matches!(p.font, Request::File(_)))
        && cx
            .try_global::<Fonts>()
            .is_none_or(|f| f.installed.is_none())
    {
        let names = crate::theme::font_names(cx);
        cx.default_global::<Fonts>().installed =
            Some(names.iter().map(|s| s.to_string()).collect());
    }
    let state = cx.default_global::<Fonts>();
    state.surfaces[usize::from(tv)] = pack.map(|p| {
        let status = p.font.activate(
            &mut state.budget,
            state.installed.as_deref().unwrap_or_default(),
            |bytes| text.add_fonts(vec![std::borrow::Cow::Owned(bytes)]),
        );
        // Some platforms accept a face for fallback only. Registering its
        // bytes does not mean that it can be used as the primary UI family.
        let status = match status {
            Status::Active(ref name)
                if text
                    .get_font_for_id(text.resolve_font(&gpui_kit::font(name.clone())))
                    .is_none_or(|font| font.family.as_ref() != name) =>
            {
                Status::Unavailable
            }
            status => status,
        };
        let source = p.font_source(tv).unwrap_or(p);
        (source.manifest.id.clone(), source.is_dev, status)
    });
}

pub fn status(cx: &App, tv: bool) -> Option<&Status> {
    Some(
        &cx.try_global::<Fonts>()?.surfaces[usize::from(tv)]
            .as_ref()?
            .2,
    )
}

pub fn family(prefs: &UiPrefs, tv: bool, cx: &App) -> Option<SharedString> {
    if !prefs.pack_layout.font || crate::theme::system_contrast(cx) {
        return None;
    }
    let (id, preview, status) = cx.try_global::<Fonts>()?.surfaces[usize::from(tv)].as_ref()?;
    let current = if tv {
        prefs.pack_slots.effective_bigpicture_pack()
    } else {
        irori_packs::composition::PackSlotKind::Font.effective(&prefs.pack_slots)
    };
    if !preview && current != Some(id.as_str()) {
        return None;
    }
    Some(match status {
        Status::Active(name) => SharedString::from(name.clone()),
        Status::Builtin(choice) => match choice.as_str() {
            "mono" => crate::theme::MONO_FONT_FAMILY.into(),
            "system" => ".SystemUIFont".into(),
            "serif" if cfg!(target_os = "linux") => "Noto Serif".into(),
            "serif" => "Georgia".into(),
            _ => crate::theme::FONT_FAMILY.into(),
        },
        _ => return None,
    })
}
