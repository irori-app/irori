//! Controller preferences (`iroriController`): how controller input behaves
//! across Irori and how per-controller button remaps export to games via
//! `SDL_GAMECONTROLLERCONFIG`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Built-in default game remap profile identifier (backed by `calibrations`).
pub const DEFAULT_GAME_PROFILE_ID: &str = "default";

/// Sentinel value for per-game `controller_profile` override that disables
/// `SDL_GAMECONTROLLERCONFIG` injection for that specific game.
pub const GAME_PROFILE_OFF: &str = "off";

fn default_true() -> bool {
    true
}

/// A named in-game button remapping profile (e.g., "Nintendo A/B", "Souls",
/// "FPS Bumper Jumper") holding per-controller physical-to-logical remaps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRemapProfile {
    /// Stable identifier (slug) referenced by `active_game_profile` and
    /// per-game `iroriControllerProfile` overrides.
    pub id: String,
    /// User-visible profile name.
    pub name: String,
    /// Per-controller physical-to-logical button remaps keyed by
    /// `PadIdentity::profile_key()`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub remaps: BTreeMap<String, BTreeMap<String, String>>,
}

/// Saved SDL controller descriptor for generating `SDL_GAMECONTROLLERCONFIG`
/// strings at game launch time even when the controller is temporarily offline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdlControllerProfile {
    /// 32-character lowercase hex SDL GUID (from `gilrs::Gamepad::uuid()`).
    pub guid: String,
    /// Display name included in the SDL mapping line (commas stripped).
    pub name: String,
    /// Base `key:val` SDL mapping tokens for this controller on the current host.
    pub base_mapping: String,
}

/// Controller preferences (`iroriController`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ControllerPrefs {
    /// Hide the mouse pointer on controller input until the mouse moves
    /// (`hidePointer`, on unless turned off).
    pub hide_pointer: bool,
    /// The face button that confirms (`confirmButton`).
    pub confirm_button: ConfirmButton,
    /// The family the buttons are shown as, in hints and drawings
    /// (`glyphs`).
    pub glyphs: GlyphStyle,
    /// Buttons given another job inside Irori (`buttons`): a button's id
    /// (`south`, `east`, `west`, `north`, `left_shoulder`, `right_shoulder`,
    /// `start`, `select`) to a job (`confirm`, `back`, `alt`, `menu`,
    /// `prev_page`, `next_page`, or `none`). Buttons not listed keep their own
    /// job; entries a newer Irori writes stay here unread.
    pub buttons: BTreeMap<String, String>,
    /// Per-controller physical-to-logical button remaps (`calibrations`): maps
    /// a controller profile key (`"vvvv:pppp"` or `"name:<lowercase>"`) to a
    /// map from physical button id to logical button id. Applied inside Irori
    /// and exported to games via `SDL_GAMECONTROLLERCONFIG` as the built-in
    /// Default profile.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub calibrations: BTreeMap<String, BTreeMap<String, String>>,
    /// Saved SDL GUID and base mapping per controller profile key so
    /// `SDL_GAMECONTROLLERCONFIG` can be built deterministically on launch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sdl_profiles: BTreeMap<String, SdlControllerProfile>,
    /// Whether in-game button remapping (`SDL_GAMECONTROLLERCONFIG`) is active
    /// globally for launched games. Turning this off pauses injection without
    /// deleting saved remaps or profiles.
    #[serde(default = "default_true")]
    pub game_remap_enabled: bool,
    /// Active global game remap profile id (`None` or `"default"` uses the
    /// built-in Default profile; otherwise matches a [`GameRemapProfile::id`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_game_profile: Option<String>,
    /// User-created named in-game remap profiles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_profiles: Vec<GameRemapProfile>,
}

impl Default for ControllerPrefs {
    fn default() -> Self {
        Self {
            hide_pointer: true,
            confirm_button: ConfirmButton::Auto,
            glyphs: GlyphStyle::Auto,
            buttons: BTreeMap::new(),
            calibrations: BTreeMap::new(),
            sdl_profiles: BTreeMap::new(),
            game_remap_enabled: true,
            active_game_profile: None,
            game_profiles: Vec::new(),
        }
    }
}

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

fn slugify_profile_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() || trimmed == DEFAULT_GAME_PROFILE_ID || trimmed == GAME_PROFILE_OFF {
        "profile".to_owned()
    } else {
        trimmed.to_owned()
    }
}

impl ControllerPrefs {
    /// Active global game profile id: returns a matching custom profile id, or
    /// [`DEFAULT_GAME_PROFILE_ID`] when unset or unknown.
    pub fn active_game_profile_id(&self) -> &str {
        match self.active_game_profile.as_deref() {
            Some(id) if self.game_profiles.iter().any(|p| p.id == id) => id,
            _ => DEFAULT_GAME_PROFILE_ID,
        }
    }

    /// Look up a named custom profile by id.
    pub fn game_profile(&self, profile_id: &str) -> Option<&GameRemapProfile> {
        self.game_profiles.iter().find(|p| p.id == profile_id)
    }

    /// Per-controller remap table for `profile_id` (`"default"` uses `calibrations`).
    pub fn remaps_for_profile(
        &self,
        profile_id: &str,
    ) -> Option<&BTreeMap<String, BTreeMap<String, String>>> {
        if profile_id.is_empty() || profile_id == DEFAULT_GAME_PROFILE_ID {
            Some(&self.calibrations)
        } else {
            self.game_profiles
                .iter()
                .find(|p| p.id == profile_id)
                .map(|p| &p.remaps)
        }
    }

    /// Mutable per-controller remap table for `profile_id`.
    pub fn remaps_for_profile_mut(
        &mut self,
        profile_id: &str,
    ) -> Option<&mut BTreeMap<String, BTreeMap<String, String>>> {
        if profile_id.is_empty() || profile_id == DEFAULT_GAME_PROFILE_ID {
            Some(&mut self.calibrations)
        } else {
            self.game_profiles
                .iter_mut()
                .find(|p| p.id == profile_id)
                .map(|p| &mut p.remaps)
        }
    }

    /// Whether `profile_id` has any non-identity button remaps for `controller_key`.
    pub fn profile_has_remaps(&self, profile_id: &str, controller_key: &str) -> bool {
        self.remaps_for_profile(profile_id)
            .and_then(|table| table.get(controller_key))
            .is_some_and(|m| m.iter().any(|(phys, logical)| phys != logical))
    }

    /// Create a new named game remap profile (optionally cloning remaps from
    /// `clone_from_id`), select it as active, and return its generated id.
    pub fn create_game_profile(&mut self, name: &str, clone_from_id: Option<&str>) -> String {
        let display = name.trim();
        let display = if display.is_empty() {
            format!("Profile {}", self.game_profiles.len() + 2)
        } else {
            display.to_owned()
        };
        let base = slugify_profile_id(&display);
        let mut id = base.clone();
        let mut suffix = 2u32;
        while id == DEFAULT_GAME_PROFILE_ID
            || id == GAME_PROFILE_OFF
            || self.game_profiles.iter().any(|p| p.id == id)
        {
            id = format!("{base}-{suffix}");
            suffix = suffix.saturating_add(1);
        }
        let remaps = clone_from_id
            .and_then(|src| self.remaps_for_profile(src))
            .cloned()
            .unwrap_or_default();
        self.game_profiles.push(GameRemapProfile {
            id: id.clone(),
            name: display,
            remaps,
        });
        self.active_game_profile = Some(id.clone());
        id
    }

    /// Rename a custom game remap profile. Returns `true` when updated.
    pub fn rename_game_profile(&mut self, profile_id: &str, new_name: &str) -> bool {
        let trimmed = new_name.trim();
        if trimmed.is_empty() || profile_id == DEFAULT_GAME_PROFILE_ID {
            return false;
        }
        if let Some(profile) = self.game_profiles.iter_mut().find(|p| p.id == profile_id) {
            profile.name = trimmed.to_owned();
            true
        } else {
            false
        }
    }

    /// Delete a custom game remap profile. If it was active, switches back to
    /// the built-in Default profile.
    pub fn delete_game_profile(&mut self, profile_id: &str) -> bool {
        let before = self.game_profiles.len();
        self.game_profiles.retain(|p| p.id != profile_id);
        let removed = self.game_profiles.len() < before;
        if removed && self.active_game_profile.as_deref() == Some(profile_id) {
            self.active_game_profile = None;
        }
        removed
    }

    /// Clear all remapped buttons for `controller_key` inside `profile_id`.
    pub fn clear_game_profile(&mut self, profile_id: &str, controller_key: &str) {
        if let Some(table) = self.remaps_for_profile_mut(profile_id) {
            table.remove(controller_key);
        }
    }

    /// Build `SDL_GAMECONTROLLERCONFIG` for `profile_id` (optionally filtered to
    /// a single `controller_key`), ignoring `game_remap_enabled`.
    pub fn sdl_gamecontrollerconfig_for_profile(
        &self,
        profile_id: &str,
        controller_key: Option<&str>,
    ) -> Option<String> {
        let remaps = self.remaps_for_profile(profile_id)?;
        if let Some(key) = controller_key {
            let remap = remaps.get(key)?;
            let profile = self.sdl_profiles.get(key)?;
            return build_sdl_mapping_line(profile, remap);
        }
        let lines: Vec<String> = remaps
            .iter()
            .filter_map(|(key, remap)| {
                let profile = self.sdl_profiles.get(key)?;
                build_sdl_mapping_line(profile, remap)
            })
            .collect();
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("\n"))
        }
    }

    /// Build `SDL_GAMECONTROLLERCONFIG` for a game launch, applying a per-game
    /// `controller_profile` override when set:
    /// - `Some("off")`: disabled for this game (returns `None`).
    /// - `Some(profile_id)`: forces that profile (even if global remap is off).
    /// - `None` or empty: uses the active global profile when `game_remap_enabled`.
    pub fn sdl_gamecontrollerconfig_for_override(
        &self,
        game_override: Option<&str>,
    ) -> Option<String> {
        match game_override.map(str::trim).filter(|s| !s.is_empty()) {
            Some(GAME_PROFILE_OFF) => None,
            Some(profile_id) => self.sdl_gamecontrollerconfig_for_profile(profile_id, None),
            None => {
                if !self.game_remap_enabled {
                    return None;
                }
                self.sdl_gamecontrollerconfig_for_profile(self.active_game_profile_id(), None)
            }
        }
    }

    /// Build the `SDL_GAMECONTROLLERCONFIG` line for a single controller
    /// profile key in the active global profile when remapping is enabled.
    pub fn sdl_gamecontrollerconfig_for(&self, profile_key: &str) -> Option<String> {
        if !self.game_remap_enabled {
            return None;
        }
        self.sdl_gamecontrollerconfig_for_profile(self.active_game_profile_id(), Some(profile_key))
    }

    /// Build the combined `SDL_GAMECONTROLLERCONFIG` value (one mapping per
    /// line) for the active global profile when remapping is enabled.
    pub fn sdl_gamecontrollerconfig(&self) -> Option<String> {
        self.sdl_gamecontrollerconfig_for_override(None)
    }

    /// Copy-ready Steam Launch Options snippet (`SDL_GAMECONTROLLERCONFIG="..." %command%`)
    /// for a specific game profile id (falling back across all controllers in that profile).
    pub fn steam_launch_options_for_profile(
        &self,
        profile_id: &str,
        preferred_controller_key: Option<&str>,
    ) -> Option<String> {
        let config = preferred_controller_key
            .and_then(|key| self.sdl_gamecontrollerconfig_for_profile(profile_id, Some(key)))
            .or_else(|| self.sdl_gamecontrollerconfig_for_profile(profile_id, None))?;
        let escaped = config.replace('"', "\\\"").replace('\n', "\\n");
        Some(format!("SDL_GAMECONTROLLERCONFIG=\"{escaped}\" %command%"))
    }

    /// Copy-ready Steam Launch Options snippet for the currently active profile.
    pub fn steam_launch_options(&self, preferred_profile_key: Option<&str>) -> Option<String> {
        self.steam_launch_options_for_profile(self.active_game_profile_id(), preferred_profile_key)
    }

    /// Resolve which profile id should apply for a game with optional per-game
    /// `controller_profile` override:
    /// - `Some("off")` -> `None`
    /// - `Some(profile_id)` -> `Some(profile_id)` (if it exists or is `"default"`)
    /// - `None` or empty -> `Some(active_game_profile_id())` when `game_remap_enabled`
    pub fn resolved_profile_id_for_override<'a>(
        &'a self,
        game_override: Option<&'a str>,
    ) -> Option<&'a str> {
        match game_override.map(str::trim).filter(|s| !s.is_empty()) {
            Some(GAME_PROFILE_OFF) => None,
            Some(profile_id) => self.remaps_for_profile(profile_id).map(|_| profile_id),
            None => self
                .game_remap_enabled
                .then(|| self.active_game_profile_id()),
        }
    }

    /// Render the `gamecontrollerdb.txt`-compatible file body for `profile_id`
    /// (loaded by SDL2/SDL3 via `SDL_GAMECONTROLLERCONFIG_FILE`).
    pub fn profile_file_contents(&self, profile_id: &str) -> String {
        let display_name = match profile_id {
            "" | DEFAULT_GAME_PROFILE_ID => "Default",
            id => self.game_profile(id).map(|p| p.name.as_str()).unwrap_or(id),
        };
        let mut out = format!("# Irori controller remap profile: {display_name}\n");
        if let Some(lines) = self.sdl_gamecontrollerconfig_for_profile(profile_id, None) {
            out.push_str(&lines);
            out.push('\n');
        }
        out
    }

    /// Write `profile_id`'s SDL mapping file atomically to `path`.
    pub fn write_profile_file(
        &self,
        profile_id: &str,
        path: &std::path::Path,
    ) -> std::io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let body = self.profile_file_contents(profile_id);
        let mut tmp_os = path.as_os_str().to_os_string();
        tmp_os.push(".tmp");
        let tmp_path = std::path::PathBuf::from(tmp_os);
        std::fs::write(&tmp_path, body.as_bytes())?;
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }

    /// Sync all controller remap profile files (`default.txt` and every custom
    /// profile) into `paths.controller_dir()` so Steam Launch Options pointing
    /// to `SDL_GAMECONTROLLERCONFIG_FILE="..."` stay live automatically.
    pub fn sync_profile_files(&self, paths: &crate::Paths) {
        let default_path = paths.controller_profile_file(DEFAULT_GAME_PROFILE_ID);
        if let Err(err) = self.write_profile_file(DEFAULT_GAME_PROFILE_ID, &default_path) {
            tracing::warn!(
                path = %default_path.display(),
                error = %err,
                "failed to sync default controller SDL profile file"
            );
        }
        for profile in &self.game_profiles {
            let path = paths.controller_profile_file(&profile.id);
            if let Err(err) = self.write_profile_file(&profile.id, &path) {
                tracing::warn!(
                    profile = %profile.id,
                    path = %path.display(),
                    error = %err,
                    "failed to sync controller SDL profile file"
                );
            }
        }
    }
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

/// The face button that confirms (`confirmButton`). Values a newer Irori
/// writes read as [`ConfirmButton::Auto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmButton {
    /// The bottom one, or the right one on Nintendo's layout.
    #[default]
    Auto,
    /// The bottom one (A on Xbox, ✕ on PlayStation, B on Nintendo).
    South,
    /// The right one (B on Xbox, ○ on PlayStation, A on Nintendo).
    East,
}

impl<'de> Deserialize<'de> for ConfirmButton {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "south" => ConfirmButton::South,
            "east" => ConfirmButton::East,
            _ => ConfirmButton::Auto,
        })
    }
}

/// The family buttons are shown as (`glyphs`). Values a newer Irori writes
/// read as [`GlyphStyle::Auto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GlyphStyle {
    /// As the controller in hand prints them.
    #[default]
    Auto,
    Xbox,
    PlayStation,
    Nintendo,
}

impl<'de> Deserialize<'de> for GlyphStyle {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "xbox" => GlyphStyle::Xbox,
            "play_station" | "playstation" => GlyphStyle::PlayStation,
            "nintendo" => GlyphStyle::Nintendo,
            _ => GlyphStyle::Auto,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_read_as_the_defaults() {
        let prefs: ControllerPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs, ControllerPrefs::default());
        assert!(prefs.hide_pointer);
        let prefs: ControllerPrefs = serde_json::from_str(r#"{"hidePointer":false}"#).unwrap();
        assert!(!prefs.hide_pointer);
    }

    #[test]
    fn choices_round_trip_and_unknown_ones_read_as_automatic() {
        let prefs = ControllerPrefs {
            confirm_button: ConfirmButton::East,
            glyphs: GlyphStyle::PlayStation,
            buttons: [("west".to_owned(), "menu".to_owned())].into(),
            ..ControllerPrefs::default()
        };
        let json = serde_json::to_value(&prefs).unwrap();
        assert_eq!(json["confirmButton"], "east");
        assert_eq!(json["glyphs"], "play_station");
        assert_eq!(json["buttons"]["west"], "menu");
        let back: ControllerPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(back, prefs);
        let newer: ControllerPrefs =
            serde_json::from_str(r#"{"confirmButton":"left","glyphs":"steam"}"#).unwrap();
        assert_eq!(newer.confirm_button, ConfirmButton::Auto);
        assert_eq!(newer.glyphs, GlyphStyle::Auto);
    }

    #[test]
    fn calibrations_round_trip_and_omit_when_empty() {
        let empty = ControllerPrefs::default();
        let empty_json = serde_json::to_value(&empty).unwrap();
        assert!(empty_json.get("calibrations").is_none());
        assert!(empty_json.get("sdlProfiles").is_none());

        let mut map = BTreeMap::new();
        map.insert("south".to_owned(), "east".to_owned());
        map.insert("left_trigger".to_owned(), "left_trigger".to_owned());
        let mut prefs = ControllerPrefs::default();
        prefs.calibrations.insert("045e:0b12".to_owned(), map);

        let json = serde_json::to_value(&prefs).unwrap();
        assert_eq!(json["calibrations"]["045e:0b12"]["south"], "east");
        let back: ControllerPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(back, prefs);
    }

    #[test]
    fn sdl_gamecontrollerconfig_swaps_remapped_buttons_and_builds_steam_snippet() {
        let mut prefs = ControllerPrefs::default();
        let profile = SdlControllerProfile {
            guid: "030000004c050000e60c000011810000".into(),
            name: "PS5, Controller".into(),
            base_mapping: "a:b0,b:b1,x:b3,y:b2,leftshoulder:b4,rightshoulder:b5,leftx:a0,lefty:a1"
                .into(),
        };
        prefs.sdl_profiles.insert("054c:0ce6".into(), profile);

        // Identity calibration emits nothing.
        let mut identity = BTreeMap::new();
        identity.insert("south".into(), "south".into());
        prefs.calibrations.insert("054c:0ce6".into(), identity);
        assert_eq!(prefs.sdl_gamecontrollerconfig(), None);

        // Swapping South <-> East rewrites a:b1 and b:b0 while keeping x/y/axes intact.
        let mut swap = BTreeMap::new();
        swap.insert("south".into(), "east".into());
        swap.insert("east".into(), "south".into());
        prefs.calibrations.insert("054c:0ce6".into(), swap);

        let line = prefs
            .sdl_gamecontrollerconfig_for("054c:0ce6")
            .expect("generated SDL mapping");
        assert!(line.starts_with("030000004c050000e60c000011810000,PS5 Controller,"));
        assert!(
            line.contains("a:b1,"),
            "logical A gets physical East (b1): {line}"
        );
        assert!(
            line.contains("b:b0,"),
            "logical B gets physical South (b0): {line}"
        );
        assert!(line.contains("x:b3,"), "unremapped X kept: {line}");
        assert!(line.contains("leftx:a0,"), "axes preserved: {line}");

        let steam = prefs
            .steam_launch_options(Some("054c:0ce6"))
            .expect("steam snippet");
        assert!(steam.starts_with("SDL_GAMECONTROLLERCONFIG=\""));
        assert!(steam.ends_with("\" %command%"));

        // Merging preserves user's own custom SDL_GAMECONTROLLERCONFIG without duplicating.
        let mut env = BTreeMap::new();
        env.insert("SDL_GAMECONTROLLERCONFIG".into(), "custom_line".into());
        merge_sdl_gamecontrollerconfig(&mut env, &line);
        assert_eq!(
            env["SDL_GAMECONTROLLERCONFIG"],
            format!("custom_line\n{line}")
        );
        merge_sdl_gamecontrollerconfig(&mut env, &line);
        assert_eq!(
            env["SDL_GAMECONTROLLERCONFIG"],
            format!("custom_line\n{line}")
        );
    }

    #[test]
    fn game_remap_toggle_profiles_and_per_game_overrides() {
        let mut prefs = ControllerPrefs::default();
        let sdl = SdlControllerProfile {
            guid: "030000005e040000120b000001050000".into(),
            name: "Xbox Controller".into(),
            base_mapping: "a:b0,b:b1,x:b2,y:b3,leftshoulder:b4,rightshoulder:b5".into(),
        };
        prefs.sdl_profiles.insert("045e:0b12".into(), sdl);

        // Put A<->B swap in Default profile.
        let mut default_swap = BTreeMap::new();
        default_swap.insert("south".into(), "east".into());
        default_swap.insert("east".into(), "south".into());
        prefs.calibrations.insert("045e:0b12".into(), default_swap);

        // Create a named profile ("Bumper Jumper") with A<->LB swap.
        let fps_id = prefs.create_game_profile("Bumper Jumper", None);
        assert_eq!(prefs.active_game_profile_id(), fps_id);
        let mut fps_swap = BTreeMap::new();
        fps_swap.insert("south".into(), "left_shoulder".into());
        fps_swap.insert("left_shoulder".into(), "south".into());
        prefs
            .remaps_for_profile_mut(&fps_id)
            .unwrap()
            .insert("045e:0b12".into(), fps_swap);

        // Global enabled + active profile = Bumper Jumper -> emits a:b4, leftshoulder:b0.
        let active_cfg = prefs.sdl_gamecontrollerconfig().unwrap();
        assert!(active_cfg.contains("a:b4,") && active_cfg.contains("leftshoulder:b0,"));

        // Per-game override "off" suppresses injection even while global is on.
        assert_eq!(
            prefs.sdl_gamecontrollerconfig_for_override(Some(GAME_PROFILE_OFF)),
            None
        );

        // Disabling global remap pauses injection for games without override...
        prefs.game_remap_enabled = false;
        assert_eq!(prefs.sdl_gamecontrollerconfig(), None);
        assert_eq!(prefs.sdl_gamecontrollerconfig_for("045e:0b12"), None);
        // ...while a per-game override explicitly picking Default or Bumper Jumper still applies!
        let forced_default = prefs
            .sdl_gamecontrollerconfig_for_override(Some(DEFAULT_GAME_PROFILE_ID))
            .unwrap();
        assert!(forced_default.contains("a:b1,") && forced_default.contains("b:b0,"));
        let forced_fps = prefs
            .sdl_gamecontrollerconfig_for_override(Some(&fps_id))
            .unwrap();
        assert!(forced_fps.contains("a:b4,"));

        // Steam snippet stays available for manual per-game copy even when global is off.
        assert!(prefs.steam_launch_options(Some("045e:0b12")).is_some());

        // Renaming and deleting custom profile falls back cleanly to default.
        assert!(prefs.rename_game_profile(&fps_id, "FPS Jump"));
        assert_eq!(prefs.game_profile(&fps_id).unwrap().name, "FPS Jump");
        assert!(prefs.delete_game_profile(&fps_id));
        assert_eq!(prefs.active_game_profile_id(), DEFAULT_GAME_PROFILE_ID);
    }

    #[test]
    fn profile_file_sync_and_combined_steam_launch_options() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::Paths::under(dir.path());
        let mut prefs = ControllerPrefs::default();
        prefs.sdl_profiles.insert(
            "045e:0b12".into(),
            SdlControllerProfile {
                guid: "030000005e040000120b000001050000".into(),
                name: "Xbox Controller".into(),
                base_mapping: "a:b0,b:b1,x:b2,y:b3".into(),
            },
        );
        let id = prefs.create_game_profile("Teste", None);
        let mut swap = BTreeMap::new();
        swap.insert("south".into(), "east".into());
        swap.insert("east".into(), "south".into());
        prefs
            .remaps_for_profile_mut(&id)
            .unwrap()
            .insert("045e:0b12".into(), swap);

        prefs.sync_profile_files(&paths);
        let file = paths.controller_profile_file(&id);
        let body = std::fs::read_to_string(&file).unwrap();
        assert!(body.contains("# Irori controller remap profile: Teste"));
        assert!(body.contains("a:b1,"));
        assert!(body.contains("b:b0,"));

        let prefix = steam_env_prefix_for_profile_file(&file);
        assert!(prefix.starts_with("SDL_GAMECONTROLLERCONFIG_FILE=\""));

        // Alone -> ends with %command%.
        let solo = combine_steam_launch_options(Some(&prefix), None).unwrap();
        assert_eq!(solo, format!("{prefix} %command%"));

        // Combined with MangoHud -> single %command% at the end with both active.
        let hud = "MANGOHUD_CONFIGFILE=\"/tmp/global.conf\" MANGOHUD_PRESETSFILE=\"/tmp/global_presets.conf\" mangohud --dlsym %command%";
        let both = combine_steam_launch_options(Some(&prefix), Some(hud)).unwrap();
        assert_eq!(both, format!("{prefix} {hud}"));
        assert_eq!(both.matches("%command%").count(), 1);
    }
}
