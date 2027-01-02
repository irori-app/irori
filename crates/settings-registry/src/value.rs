//! Pure value logic behind the settings form: JSON path access, text
//! conversion and validation, override planning and list-editor rules.

use anyhow::{Context as _, Result};
use irori_settings_schema::settings::{GameSettings, GameSettingsOverrides};
use irori_ui::i18n::{t, t_args};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::TextKind;

/// First segment of a dotted path: the key stored in a game's override map.
pub use crate::override_key;

pub use crate::values::{bool_at, get_path};

/// Set the value at a dotted path, creating intermediate objects. Returns
/// false when an intermediate value is not an object.
pub fn set_path(root: &mut Value, path: &str, value: Value) -> bool {
    let mut cur = root;
    let mut segs = path.split('.').peekable();
    while let Some(seg) = segs.next() {
        if !cur.is_object() {
            if cur.is_null() {
                *cur = Value::Object(Map::new());
            } else {
                return false;
            }
        }
        let Value::Object(map) = cur else {
            return false;
        };
        if segs.peek().is_none() {
            map.insert(seg.to_string(), value);
            return true;
        }
        cur = map.entry(seg.to_string()).or_insert(Value::Null);
    }
    false
}

/// `item` with the value at `path` replaced, through a JSON round-trip.
pub fn with_path<T: Serialize + DeserializeOwned>(item: &T, path: &str, value: Value) -> Result<T> {
    let mut json = serde_json::to_value(item).context("serializing settings")?;
    if !set_path(&mut json, path, value) {
        anyhow::bail!("{path} is not a settings key");
    }
    serde_json::from_value(json).with_context(|| format!("invalid value for {path}"))
}

/// The override to store for the key owning `path` after the user sets
/// `path` to `value` in a game whose effective settings are `effective`:
/// `None` when the result equals the global default (the game keeps
/// inheriting it), the new value of the whole key otherwise. Nested paths
/// (`gamescope.fpsLimiter`) override the whole parent object.
pub fn plan_game_write(
    defaults: &GameSettings,
    effective: &GameSettings,
    path: &str,
    value: Value,
) -> Result<Option<Value>> {
    let key = override_key(path);
    let next = with_path(effective, path, value)?;
    let next_json = serde_json::to_value(&next)?;
    let new = next_json.get(key).cloned().unwrap_or(Value::Null);
    // Lists that merge by key keep only the game's own entries, and
    // removals of the default entries the user took out.
    Ok(GameSettingsOverrides::override_value(defaults, key, new))
}

/// A user edit pins even a matching value. Reset is a separate operation.
pub fn explicit_edit(
    defaults: &GameSettings,
    effective: &GameSettings,
    overrides: &GameSettingsOverrides,
    path: &str,
    value: Value,
) -> Result<Option<Value>> {
    let key = override_key(path);
    if let Some((parent, leaf)) = path.split_once('.')
        && matches!(parent, "gamescope" | "iroriReplay")
    {
        let next = serde_json::to_value(with_path(effective, path, value)?)?;
        let mut fields = overrides
            .0
            .get(key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        fields.insert(leaf.into(), next[key][leaf].clone());
        return Ok(Some(Value::Object(fields)));
    }
    if key == path && !value.is_array() && !value.is_null() {
        let next = serde_json::to_value(with_path(effective, path, value)?)?;
        return Ok(next.get(key).cloned());
    }
    plan_game_write(defaults, effective, path, value)
}

/// Internal catalog and save-matching pin keys stored in per-game JSON that
/// are not user-facing tuning overrides in `Game Settings -> Customizations`.
const METADATA_PIN_KEYS: &[&str] = &[
    "iroriLudusaviTitle",
    "iroriLudusaviSavePaths",
    "iroriHltbId",
    "iroriIgdbId",
    "iroriVndbId",
    "iroriGameDbId",
    "iroriLaunchBoxId",
    "iroriLutrisSlug",
    "iroriSteamAppId",
    "iroriUmuId",
    "iroriRaGameId",
];

/// Feature-panel keys whose stored object/toggle is currently off (or
/// inheriting global) and matches the inherited default's off state, so
/// dormant saved parameters do not clutter `Customizations` until re-enabled.
fn is_dormant_feature_override(
    key: &str,
    defaults: &GameSettings,
    effective: &GameSettings,
) -> bool {
    match key {
        "gamescope" => !effective.gamescope.is_enabled() && !defaults.gamescope.is_enabled(),
        "iroriLsfg" => !effective.lsfg.enabled && !defaults.lsfg.enabled,
        "iroriAfmf" => !effective.afmf.enabled && !defaults.afmf.enabled,
        "iroriVkBasalt" => !effective.vkbasalt.enabled && !defaults.vkbasalt.enabled,
        "iroriReplay" => !effective.replay.enabled && !defaults.replay.enabled,
        "iroriSmoothMotion" => !effective.smooth_motion && !defaults.smooth_motion,
        "iroriSmoothMotionGraphicsQueue" => !effective.smooth_motion,
        "iroriGameHud" => {
            effective.game_hud.mode == irori_settings_schema::GameHudMode::InheritGlobal
                && defaults.game_hud.mode == irori_settings_schema::GameHudMode::InheritGlobal
        }
        _ => false,
    }
}

/// Include explicit choices even when the global value later coincides,
/// excluding internal metadata pin IDs and dormant off feature panels.
pub fn effective_overrides(
    defaults: &GameSettings,
    overrides: &GameSettingsOverrides,
) -> Vec<String> {
    if overrides.0.is_empty() {
        return Vec::new();
    }
    let Ok(Value::Object(d)) = serde_json::to_value(defaults) else {
        return Vec::new();
    };
    let effective = overrides.apply(defaults);

    overrides
        .0
        .keys()
        .filter(|k| {
            let key = k.as_str();
            d.contains_key(key)
                && !METADATA_PIN_KEYS.contains(&key)
                && !is_dormant_feature_override(key, defaults, &effective)
        })
        .cloned()
        .collect()
}

/// Text shown in an input for a stored value.
pub fn value_to_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Convert input text into the stored value, or a user-facing reason why it
/// is invalid.
pub fn text_to_value(text: &str, kind: TextKind) -> Result<Value, String> {
    let text = text.trim();
    match kind {
        TextKind::Plain | TextKind::Directory | TextKind::File | TextKind::Secret => {
            Ok(Value::String(text.to_string()))
        }
        TextKind::Digits { max_len } => {
            if !text.chars().all(|c| c.is_ascii_digit()) {
                return Err(t("settings.validate.whole_number").into());
            }
            if text.len() > max_len {
                return Err(t_args(
                    "settings.validate.max_digits",
                    &[("count", &max_len.to_string())],
                )
                .into());
            }
            if !text.is_empty() && text.trim_start_matches('0').is_empty() {
                return Err(t("settings.validate.above_zero").into());
            }
            Ok(Value::String(text.to_string()))
        }
        TextKind::Number { min, max } => {
            let n: u32 = text
                .parse()
                .map_err(|_| t("settings.validate.whole_number").to_string())?;
            if n < min || n > max {
                return Err(t_args(
                    "settings.validate.number_range",
                    &[("min", &min.to_string()), ("max", &max.to_string())],
                )
                .into());
            }
            Ok(Value::from(n))
        }
    }
}

/// Extra checks on game arguments: environment variables and Steam's
/// `%command%` syntax don't belong there.
pub fn validate_launcher_args(args: &str) -> Result<(), String> {
    if args.contains("%command%") {
        return Err(t("settings.validate.args_command_syntax").into());
    }
    let looks_like_env = args.split_whitespace().any(|w| {
        w.split_once('=').is_some_and(|(k, v)| {
            !k.is_empty()
                && !v.is_empty()
                && k.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                && !k.starts_with('-')
        })
    });
    if looks_like_env {
        return Err(t("settings.validate.args_env_vars").into());
    }
    Ok(())
}

/// Check a Discord application ID: empty (presence off) or a 17–20 digit
/// snowflake as shown on discord.com/developers.
pub fn validate_discord_client_id(id: &str) -> Result<(), String> {
    let id = id.trim();
    if id.is_empty() {
        return Ok(());
    }
    if !id.chars().all(|c| c.is_ascii_digit()) || !(17..=20).contains(&id.len()) {
        return Err(t("settings.validate.discord_id").into());
    }
    Ok(())
}

/// Check a sideloaded game's watched process substring: empty clears it,
/// otherwise require at least 3 characters so broad substrings don't match
/// unrelated desktop processes.
pub fn validate_session_track_process(query: &str) -> Result<(), String> {
    let query = query.trim();
    if query.is_empty() || query.chars().count() >= 3 {
        return Ok(());
    }
    Err(t("settings.validate.track_process_short").into())
}

/// Validate an environment variable name against the other rows
/// (`skip` is the row being edited).
pub fn validate_env_key(
    key: &str,
    existing: &[String],
    skip: Option<usize>,
) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err(t("settings.validate.env_name_empty").into());
    }
    if key.contains('=') {
        return Err(t("settings.validate.env_name_equals").into());
    }
    if key.chars().any(char::is_whitespace) {
        return Err(t("settings.validate.env_name_spaces").into());
    }
    if existing
        .iter()
        .enumerate()
        .any(|(i, k)| Some(i) != skip && k == key)
    {
        return Err(t_args("settings.validate.env_name_taken", &[("name", key)]).into());
    }
    Ok(key.to_string())
}

/// A DLL override row: the DLL's name and its mode in Wine's spelling (the
/// mode may be typed as Wine or Lutris write it: `n,b`, `native`,
/// `disabled`). `skip` is the row being edited.
pub fn validate_dll_override(
    name: &str,
    mode: &str,
    existing: &[String],
    skip: Option<usize>,
) -> Result<(String, String), String> {
    let Some(dll) = irori_core::dll_override::dll_name(name) else {
        return Err(t("settings.validate.dll_name_invalid").into());
    };
    let mode = match irori_core::DllMode::parse(mode) {
        Some(m) if !mode.trim().is_empty() => m,
        _ => return Err(t("settings.validate.dll_mode_invalid").into()),
    };
    let same = |a: &str| {
        let a = a.trim().to_ascii_lowercase();
        a.strip_suffix(".dll").map(str::to_owned).unwrap_or(a)
    };
    if existing
        .iter()
        .enumerate()
        .any(|(i, k)| Some(i) != skip && same(k) == same(&dll))
    {
        return Err(t_args("settings.validate.env_name_taken", &[("name", &dll)]).into());
    }
    Ok((dll, mode.wine_value().to_string()))
}

/// Split `KEY=VALUE` typed into the name field while the value is empty.
pub fn split_assignment(name: &str, value: &str) -> (String, String) {
    if value.trim().is_empty()
        && let Some((k, v)) = name.split_once('=')
    {
        return (k.trim().to_string(), v.trim().to_string());
    }
    (name.trim().to_string(), value.trim().to_string())
}

/// Replace (`Some(index)`) or append a row in a JSON array of objects.
pub fn upsert_row(rows: &Value, index: Option<usize>, row: Value) -> Value {
    let mut list = rows.as_array().cloned().unwrap_or_default();
    match index {
        Some(i) if i < list.len() => list[i] = row,
        _ => list.push(row),
    }
    Value::Array(list)
}

/// Remove a row from a JSON array.
pub fn remove_row(rows: &Value, index: usize) -> Value {
    let mut list = rows.as_array().cloned().unwrap_or_default();
    if index < list.len() {
        list.remove(index);
    }
    Value::Array(list)
}

/// What a block of environment text holds: the variables, and what a
/// launch line such as ProtonDB's `A=1 gamemoderun %command% -dx11` says
/// around the game.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EnvText {
    /// `NAME=value` pairs in order; a name written twice keeps its last value.
    pub vars: Vec<(String, String)>,
    /// `gamemoderun` came before `%command%`.
    pub game_mode: bool,
    /// `mangohud` came before `%command%`.
    pub mangohud: bool,
    /// Any other program before `%command%`, with its arguments.
    pub wrapper: Option<(String, String)>,
    /// What came after `%command%`: arguments for the game.
    pub args: Vec<String>,
}

/// The game's place in a launch line, as Steam and ProtonDB write it.
const COMMAND: &str = "%command%";

/// The variables as text, one `NAME=value` per line.
pub fn env_text(rows: &[(String, String)]) -> String {
    rows.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Read environment text: one `NAME=value` per line (an `export ` before it
/// and `#` comments are allowed), several assignments on one line, or a
/// launch line around `%command%`. A value on its own line is kept as
/// written, spaces and quotes included, as the list editor keeps it. The
/// error names the line that isn't an assignment.
pub fn parse_env_text(text: &str) -> Result<EnvText, String> {
    let mut out = EnvText::default();
    let set = |out: &mut EnvText, key: &str, value: &str| -> Result<(), String> {
        let key = validate_env_key(key, &[], None)?;
        out.vars.retain(|(k, _)| *k != key);
        out.vars.push((key, value.to_string()));
        Ok(())
    };
    for (ix, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || {
            t_args(
                "settings.env_text.not_assignment",
                &[("line", &(ix + 1).to_string())],
            )
        };
        let tokens = irori_core::cmd_spec::split_args(line);
        if tokens.iter().any(|t| t == COMMAND) {
            let mut before = Vec::new();
            let mut after = false;
            for token in tokens {
                if after {
                    out.args.push(token);
                } else if token == COMMAND {
                    after = true;
                } else if before.is_empty()
                    && let Some((k, v)) = assignment(&token)
                {
                    set(&mut out, k, v)?;
                } else {
                    before.push(token);
                }
            }
            read_wrappers(&mut out, before);
            continue;
        }
        if tokens.len() > 1
            && let Some(pairs) = tokens
                .iter()
                .map(|t| assignment(t))
                .collect::<Option<Vec<_>>>()
        {
            for (k, v) in pairs {
                set(&mut out, k, v)?;
            }
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| bad().to_string())?;
        set(&mut out, key, value.trim())?;
    }
    Ok(out)
}

/// Arguments as one line for the launch arguments field: an argument with a
/// blank in it is put in double quotes, which Windows' rules and this
/// system's both read back as one argument.
pub fn join_launch_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() || a.contains(char::is_whitespace) {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `NAME=value` when `token` is an assignment to a plain variable name.
fn assignment(token: &str) -> Option<(&str, &str)> {
    let (k, v) = token.split_once('=')?;
    let valid = !k.is_empty()
        && !k.starts_with(|c: char| c.is_ascii_digit())
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    valid.then_some((k, v))
}

/// The programs written before `%command%`: GameMode and MangoHud become
/// their switches, anything else the wrapper it is.
fn read_wrappers(out: &mut EnvText, mut tokens: Vec<String>) {
    loop {
        match tokens.first().map(String::as_str) {
            Some("gamemoderun") => {
                out.game_mode = true;
                tokens.remove(0);
            }
            Some("mangohud") => {
                out.mangohud = true;
                tokens.remove(0);
                if tokens.first().is_some_and(|t| t == "--dlsym") {
                    tokens.remove(0);
                }
            }
            _ => break,
        }
    }
    if tokens.is_empty() {
        return;
    }
    let exe = tokens.remove(0);
    out.wrapper = Some((exe, join_launch_args(&tokens)));
}

#[cfg(test)]
mod tests;
