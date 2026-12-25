//! SDL GameController mapping and Steam launch-option helpers for
//! [`ControllerPrefs`](super::ControllerPrefs).

use std::collections::BTreeMap;

use super::SdlControllerProfile;

/// SDL2/SDL3 `platform:` tag for the current OS.
pub fn current_sdl_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "Mac OS X"
    } else if cfg!(windows) {
        "Windows"
    } else {
        "Linux"
    }
}

/// Map Irori's button id (`south`, `east`, ...) to its SDL GameController token.
pub fn button_id_to_sdl_key(id: &str) -> Option<&'static str> {
    Some(match id {
        "south" => "a",
        "east" => "b",
        "west" => "x",
        "north" => "y",
        "left_shoulder" => "leftshoulder",
        "right_shoulder" => "rightshoulder",
        "left_trigger" => "lefttrigger",
        "right_trigger" => "righttrigger",
        "left_stick" => "leftstick",
        "right_stick" => "rightstick",
        "select" => "back",
        "start" => "start",
        "guide" => "guide",
        "dpad_up" => "dpup",
        "dpad_down" => "dpdown",
        "dpad_left" => "dpleft",
        "dpad_right" => "dpright",
        _ => return None,
    })
}

/// Standard base SDL mapping tokens (`key:val` list without GUID/name/platform)
/// for a controller family and optional 32-char GUID on the current host.
pub fn default_sdl_base_mapping(family_hint: &str, guid: Option<&str>) -> &'static str {
    let guid_lower = guid.unwrap_or_default();
    let is_linux_modern_hid = guid_lower.ends_with("810000");
    if cfg!(target_os = "linux") {
        match family_hint {
            "playstation" if is_linux_modern_hid => {
                "a:b0,b:b1,x:b3,y:b2,back:b8,start:b9,guide:b10,leftshoulder:b4,rightshoulder:b5,leftstick:b11,rightstick:b12,lefttrigger:a2,righttrigger:a5,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,lefty:a1,rightx:a3,righty:a4"
            }
            "playstation" => {
                "a:b1,b:b2,x:b0,y:b3,back:b8,start:b9,guide:b12,leftshoulder:b4,rightshoulder:b5,leftstick:b10,rightstick:b11,lefttrigger:a3,righttrigger:a4,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,lefty:a1,rightx:a2,righty:a5"
            }
            "nintendo" => {
                "a:b0,b:b1,x:b3,y:b2,back:b9,start:b10,guide:b11,leftshoulder:b5,rightshoulder:b6,lefttrigger:b7,righttrigger:b8,leftstick:b12,rightstick:b13,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,lefty:a1,rightx:a2,righty:a3"
            }
            _ => {
                "a:b0,b:b1,x:b2,y:b3,back:b6,start:b7,guide:b8,leftshoulder:b4,rightshoulder:b5,leftstick:b9,rightstick:b10,lefttrigger:a2,righttrigger:a5,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,lefty:a1,rightx:a3,righty:a4"
            }
        }
    } else if family_hint == "playstation" {
        "a:b1,b:b2,x:b0,y:b3,back:b8,start:b9,guide:b12,leftshoulder:b4,rightshoulder:b5,leftstick:b10,rightstick:b11,lefttrigger:a3,righttrigger:a4,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,lefty:a1,rightx:a2,righty:a5"
    } else if family_hint == "nintendo" {
        "a:b0,b:b1,x:b2,y:b3,back:b8,start:b9,guide:b12,leftshoulder:b4,rightshoulder:b5,lefttrigger:b6,righttrigger:b7,leftstick:b10,rightstick:b11,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,lefty:a1,rightx:a2,righty:a3"
    } else {
        "a:b0,b:b1,x:b2,y:b3,back:b6,start:b7,guide:b10,leftshoulder:b4,rightshoulder:b5,leftstick:b8,rightstick:b9,lefttrigger:a2,righttrigger:a5,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,lefty:a1,rightx:a3,righty:a4"
    }
}

/// Build an SDL GUID from USB vendor/product IDs when `gilrs` did not supply
/// a hardware GUID (e.g., offline profile editing).
pub fn fallback_usb_guid(vendor: u16, product: u16) -> String {
    let [vl, vh] = vendor.to_le_bytes();
    let [pl, ph] = product.to_le_bytes();
    format!("03000000{vl:02x}{vh:02x}0000{pl:02x}{ph:02x}000000000000")
}

/// Build a single `SDL_GAMECONTROLLERCONFIG` line for `profile` with `remap`
/// (`physical_id -> logical_id`) applied. Returns `None` when `remap` has no
/// non-identity button changes.
pub fn build_sdl_mapping_line(
    profile: &SdlControllerProfile,
    remap: &BTreeMap<String, String>,
) -> Option<String> {
    let has_non_identity = remap.iter().any(|(phys, logical)| phys != logical);
    if !has_non_identity || profile.guid.len() != 32 {
        return None;
    }

    let mut base_tokens: Vec<(String, String)> = Vec::new();
    let mut base_lookup: BTreeMap<String, String> = BTreeMap::new();
    for part in profile.base_mapping.split(',') {
        let trimmed = part.trim();
        let Some((k, v)) = trimmed.split_once(':') else {
            continue;
        };
        if k.is_empty() || v.is_empty() || k == "platform" {
            continue;
        }
        base_tokens.push((k.to_owned(), v.to_owned()));
        base_lookup.insert(k.to_owned(), v.to_owned());
    }
    if base_tokens.is_empty() {
        return None;
    }

    // Apply physical -> logical remapping: logical SDL key receives the
    // physical SDL key's hardware binding token.
    let mut updated = base_lookup.clone();
    for (phys_id, logical_id) in remap {
        let (Some(phys_sdl), Some(logical_sdl)) = (
            button_id_to_sdl_key(phys_id),
            button_id_to_sdl_key(logical_id),
        ) else {
            continue;
        };
        if let Some(hw_binding) = base_lookup.get(phys_sdl) {
            updated.insert(logical_sdl.to_owned(), hw_binding.clone());
        }
    }

    let clean_name: String = profile
        .name
        .chars()
        .filter(|&c| c != ',' && c != '\n' && c != '\r' && c != '"')
        .collect();
    let display_name = if clean_name.trim().is_empty() {
        "Controller"
    } else {
        clean_name.trim()
    };

    let mut line = format!("{},{},", profile.guid, display_name);
    for (k, _) in &base_tokens {
        if let Some(val) = updated.get(k) {
            line.push_str(k);
            line.push(':');
            line.push_str(val);
            line.push(',');
        }
    }
    line.push_str("platform:");
    line.push_str(current_sdl_platform());
    line.push(',');
    Some(line)
}

/// Build the `SDL_GAMECONTROLLERCONFIG_FILE="..."` prefix for Steam Launch
/// Options (matching MangoHud's `MANGOHUD_CONFIGFILE="..."` pattern so edits
/// in Irori take effect automatically without re-pasting).
pub fn steam_env_prefix_for_profile_file(path: &std::path::Path) -> String {
    let escaped = path.display().to_string().replace('"', "\\\"");
    format!("SDL_GAMECONTROLLERCONFIG_FILE=\"{escaped}\"")
}

/// Combine an optional controller SDL env prefix and an optional HUD Steam
/// launch snippet (`... %command%`) into a single Steam Launch Options line so
/// users never have to choose between MangoHud/Metal HUD and controller remaps.
pub fn combine_steam_launch_options(
    controller_prefix: Option<&str>,
    hud_snippet: Option<&str>,
) -> Option<String> {
    let ctrl = controller_prefix.map(str::trim).filter(|s| !s.is_empty());
    let hud = hud_snippet.map(str::trim).filter(|s| !s.is_empty());
    match (ctrl, hud) {
        (Some(c), Some(h)) => Some(format!("{c} {h}")),
        (Some(c), None) => Some(format!("{c} %command%")),
        (None, Some(h)) => Some(h.to_owned()),
        (None, None) => None,
    }
}

/// Merge Irori's generated `SDL_GAMECONTROLLERCONFIG` into a game's launch
/// environment without clobbering any custom mapping the user already set.
pub fn merge_sdl_gamecontrollerconfig(env: &mut BTreeMap<String, String>, generated: &str) {
    if generated.trim().is_empty() {
        return;
    }
    match env.get_mut("SDL_GAMECONTROLLERCONFIG") {
        Some(existing) if !existing.trim().is_empty() => {
            if !existing.contains(generated) {
                if !existing.ends_with('\n') {
                    existing.push('\n');
                }
                existing.push_str(generated);
            }
        }
        _ => {
            env.insert("SDL_GAMECONTROLLERCONFIG".to_owned(), generated.to_owned());
        }
    }
}
