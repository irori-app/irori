//! Home presets and legacy sizing keys shared by pack inspection and Big Screen.
use crate::{DiagnosticSeverity, PackDiagnostic, PackManifest, manifest::BigPicturePackConfig};

pub use irori_addon_options::HOME_PRESETS as PRESETS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Small,
    #[default]
    Standard,
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HomeSizing {
    pub density: Step,
    pub height: Step,
}

impl HomeSizing {
    /// Translate legacy absolute heights to the native hero size category.
    pub fn hero_step(height: Option<f32>) -> Step {
        match height {
            Some(h) if h > 14. => Step::Large,
            Some(h) if h < 9. => Step::Small,
            _ => Step::Standard,
        }
    }
}

fn density(v: &str) -> Option<Step> {
    match v.trim().to_ascii_lowercase().as_str() {
        "compact" | "dense" => Some(Step::Small),
        "standard" => Some(Step::Standard),
        "spacious" => Some(Step::Large),
        _ => None,
    }
}

fn height(v: &str) -> Option<Step> {
    match v.trim().to_ascii_lowercase().as_str() {
        "small" => Some(Step::Small),
        "medium" => Some(Step::Standard),
        "large" => Some(Step::Large),
        _ => None,
    }
}

impl HomeSizing {
    pub fn parse(bp: &BigPicturePackConfig) -> Self {
        Self {
            density: bp
                .carousel_density
                .as_deref()
                .and_then(density)
                .unwrap_or_default(),
            height: bp
                .spotlight_height
                .as_deref()
                .and_then(height)
                .unwrap_or_default(),
        }
    }
}

pub const NATIVE_SHELVES: [&str; 11] = [
    "continue_playing",
    "favourites",
    "installed",
    "recently_added",
    "plan_to_play",
    "systems",
    "playing",
    "most_played",
    "forgotten",
    "pick_of_the_day",
    "stores",
];

#[derive(Debug, PartialEq, Eq)]
pub enum ShelfSpec<'a> {
    Native(&'a str),
    Smart(&'a str),
    Manual(&'a str),
    Extension(&'a str),
    Collections,
    Extensions,
}

pub fn shelf_spec(raw: &str) -> Option<ShelfSpec<'_>> {
    let trimmed = raw.trim();
    match trimmed {
        "all_collections" | "collections:*" | "*" => return Some(ShelfSpec::Collections),
        "all_extension_shelves" | "extensions:*" | "ext:*" => return Some(ShelfSpec::Extensions),
        _ => {}
    }
    let (prefix, rest) = trimmed.split_once(':').unwrap_or(("native", trimmed));
    let value = rest.trim();
    if value.is_empty() {
        return None;
    }
    match prefix.trim().to_ascii_lowercase().as_str() {
        "native" if NATIVE_SHELVES.contains(&value) => Some(ShelfSpec::Native(value)),
        "smart" | "smart_category" => Some(ShelfSpec::Smart(value)),
        "manual" | "collection" | "manual_collection" => Some(ShelfSpec::Manual(value)),
        "ext" | "extension" | "extension_shelf" => Some(ShelfSpec::Extension(value)),
        _ => None,
    }
}

fn choice(raw: &str, choices: &[&str]) -> bool {
    choices
        .iter()
        .any(|item| raw.trim().eq_ignore_ascii_case(item))
}

const KEYS: [(&str, &str); 13] = [
    ("bigpicture.osk_key", "use a hexadecimal key color"),
    ("bigpicture.glass_opacity", "use a number from 0 to 1"),
    (
        "bigpicture.layout_preset",
        "choose a visible Home layout. Retired and unknown presets use Cinema",
    ),
    (
        "bigpicture.carousel_density",
        "use compact, standard or spacious",
    ),
    ("bigpicture.spotlight_height", "use small, medium or large"),
    (
        "bigpicture.covers.shape",
        "use auto, portrait, square or landscape",
    ),
    ("bigpicture.covers.size", "use small, medium or large"),
    ("bigpicture.covers.corners", "use sharp, rounded or round"),
    (
        "bigpicture.covers.expand_focused_cover",
        "use true or false",
    ),
    ("bigpicture.focus.style", "use ring, glow or both"),
    ("bigpicture.focus.scale", "use 1.0 to 1.35"),
    ("bigpicture.focus.border_width_px", "use 1 to 8"),
    (
        "bigpicture.shelves",
        "supply at least one native, collection or extension shelf and check each ID",
    ),
];

fn values(bp: &BigPicturePackConfig) -> [Option<bool>; KEYS.len()] {
    let covers = bp.covers.as_ref();
    let focus = bp.focus.as_ref();
    [
        bp.osk_key
            .as_deref()
            .map(|color| crate::parse_hex_rgba(color).is_ok()),
        bp.glass_opacity.map(|alpha| (0.0..=1.).contains(&alpha)),
        bp.layout_preset.as_deref().map(|v| choice(v, &PRESETS)),
        bp.carousel_density.as_deref().map(|v| density(v).is_some()),
        bp.spotlight_height.as_deref().map(|v| height(v).is_some()),
        covers
            .and_then(|c| c.shape.as_deref())
            .map(|v| matches!(v.trim(), "auto" | "portrait" | "square" | "landscape")),
        covers
            .and_then(|c| c.size.as_deref())
            .map(|v| height(v).is_some()),
        covers
            .and_then(|c| c.corners.as_deref())
            .map(|v| choice(v, &["sharp", "rounded", "round"])),
        covers.and_then(|c| c.expand_focused_cover).map(|_| true),
        focus
            .and_then(|f| f.style.as_deref())
            .map(|v| choice(v, &["ring", "glow", "both"])),
        focus
            .and_then(|f| f.scale)
            .map(|v| (1.0..=1.35).contains(&v)),
        focus
            .and_then(|f| f.border_width_px)
            .map(|v| (1.0..=8.0).contains(&v)),
        bp.shelves
            .as_ref()
            .map(|v| !v.is_empty() && v.iter().all(|item| shelf_spec(item).is_some())),
    ]
}

pub(crate) fn requirement(m: &PackManifest, key: &str) -> Option<bool> {
    if key == "bigpicture.home" {
        return Some(
            m.bigpicture
                .as_ref()
                .is_some_and(|b| crate::regions::Home::read(b).is_ok_and(|v| v.is_some())),
        );
    }
    KEYS.iter().position(|(name, _)| *name == key).map(|i| {
        m.bigpicture
            .as_ref()
            .is_some_and(|bp| values(bp)[i] == Some(true))
    })
}

pub(crate) fn diagnose(m: &PackManifest, out: &mut Vec<PackDiagnostic>) {
    let Some(bp) = &m.bigpicture else { return };
    if let Err(err) = crate::regions::Home::read(bp) {
        out.push(PackDiagnostic {
            severity: DiagnosticSeverity::Warning,
            code: "bigpicture.home".into(),
            field_path: "bigpicture.home".into(),
            message: format!("Using standard shelf settings. {err}"),
            contrast: None,
            fix: None,
        });
    }
    for ((key, hint), ok) in KEYS.into_iter().zip(values(bp)) {
        if ok == Some(false) {
            out.push(PackDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "bigpicture.layout".into(),
                field_path: key.into(),
                message: format!("{key}: {hint}"),
                contrast: None,
                fix: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn required_keyboard_and_glass_are_present_and_valid() {
        let mut m: PackManifest = serde_json::from_value(serde_json::json!({
            "manifest_version":2, "id":"community.tv", "name":"TV", "version":"1.0.0",
            "bigpicture":{"osk_key":"#ffcc88","glass_opacity":0.75},
            "requires_features":["bigpicture.osk_key","bigpicture.glass_opacity"]
        }))
        .unwrap();
        crate::layout::check_requirements(&m).unwrap();
        m.bigpicture.as_mut().unwrap().glass_opacity = Some(1.1);
        assert!(crate::layout::check_requirements(&m).is_err());
        m.bigpicture.as_mut().unwrap().glass_opacity = Some(1.);
        m.bigpicture.as_mut().unwrap().osk_key = None;
        assert!(crate::layout::check_requirements(&m).is_err());
        m.bigpicture.as_mut().unwrap().osk_key = Some("unreadable".into());
        assert!(crate::layout::check_requirements(&m).is_err());
    }

    #[test]
    fn required_home_fields_and_retired_names() {
        let mut m:PackManifest=serde_json::from_value(serde_json::json!({
            "manifest_version":2,"id":"community.tv","name":"TV","version":"1.0.0",
            "bigpicture":{"glass_opacity":0.86,"osk_key":"#304050","layout_preset":"dock","carousel_density":"standard","spotlight_height":"small",
                "covers":{"shape":"auto","size":"small","corners":"sharp","expand_focused_cover":false},
                "focus":{"style":"both","scale":1.05,"border_width_px":3},"shelves":["installed","collection:Local","ext:*"]},
            "requires_features":KEYS.map(|(k,_)|k)
        })).unwrap();
        crate::layout::check_requirements(&m).unwrap();
        let bp = m.bigpicture.as_mut().unwrap();
        bp.layout_preset = Some("carousel".into());
        bp.shelves = Some(vec!["ext: ".into()]);
        bp.focus.as_mut().unwrap().scale = Some(10.);
        assert!(crate::layout::check_requirements(&m).is_err());
        m.extra.remove("requires_features");
        crate::layout::check_requirements(&m).unwrap();
        let mut diagnostics = Vec::new();
        diagnose(&m, &mut diagnostics);
        assert_eq!(diagnostics.len(), 3);
    }
}
