//! Pure value logic behind the settings form: JSON path access, text
//! conversion and validation, override planning and list-editor rules.

use anyhow::{Context as _, Result};
use irori_core::GamescopeSettings;
use irori_core::settings::{GameSettings, GameSettingsOverrides};
use irori_ui::i18n::{t, t_args};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::registry::TextKind;

/// First segment of a dotted path: the key stored in a game's override map.
pub fn override_key(path: &str) -> &str {
    path.split('.').next().unwrap_or(path)
}

/// The value at a dotted path.
pub fn get_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(root, |v, seg| v.get(seg))
}

/// The boolean at a dotted path; false when it isn't one. Gamescope's switch
/// has no stored value until it is first used, so it is read as Irori reads
/// it at launch.
pub fn bool_at(root: &Value, path: &str) -> bool {
    if path == "gamescope.iroriEnabled" {
        return root
            .get("gamescope")
            .and_then(|v| serde_json::from_value::<GamescopeSettings>(v.clone()).ok())
            .is_some_and(|g| g.is_enabled());
    }
    get_path(root, path)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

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
pub(crate) fn explicit_edit(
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

/// Include explicit choices even when the global value later coincides.
pub fn effective_overrides(
    defaults: &GameSettings,
    overrides: &GameSettingsOverrides,
) -> Vec<String> {
    let Ok(Value::Object(d)) = serde_json::to_value(defaults) else {
        return Vec::new();
    };

    overrides
        .0
        .keys()
        .filter(|k| d.contains_key(k.as_str()))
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
        let tokens = irori_core::process::split_args(line);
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
mod tests {
    use super::*;

    #[test]
    fn environment_text_reads_lines_and_launch_lines() {
        let rows = vec![
            ("DXVK_HUD".to_string(), "fps".to_string()),
            ("WINEDLLOVERRIDES".to_string(), "dxgi=n,b".to_string()),
        ];
        let text = env_text(&rows);
        assert_eq!(text, "DXVK_HUD=fps\nWINEDLLOVERRIDES=dxgi=n,b");
        assert_eq!(parse_env_text(&text).unwrap().vars, rows);

        let parsed = parse_env_text(
            "# from the wiki\n\nexport A=1\nLABEL=two words\nQUOTED=\"x y\"\nB=2 C=3\nA=4\n",
        )
        .unwrap();
        assert_eq!(
            parsed.vars,
            vec![
                ("LABEL".into(), "two words".into()),
                ("QUOTED".into(), "\"x y\"".into()),
                ("B".into(), "2".into()),
                ("C".into(), "3".into()),
                ("A".into(), "4".into()),
            ]
        );
        assert!(parsed.args.is_empty() && parsed.wrapper.is_none());

        let line = parse_env_text(
            "PROTON_USE_WINED3D=1 DXVK_ASYNC=\"1\" gamemoderun mangohud --dlsym %command% -dx11 \"-name x\"",
        )
        .unwrap();
        assert_eq!(
            line.vars,
            vec![
                ("PROTON_USE_WINED3D".into(), "1".into()),
                ("DXVK_ASYNC".into(), "1".into()),
            ]
        );
        assert!(line.game_mode && line.mangohud);
        assert_eq!(line.wrapper, None);
        assert_eq!(line.args, vec!["-dx11".to_string(), "-name x".to_string()]);

        let scope = parse_env_text("gamescope -W 1920 -f -- %command%").unwrap();
        assert_eq!(
            scope.wrapper,
            Some(("gamescope".into(), "-W 1920 -f --".into()))
        );
        assert!(scope.vars.is_empty() && !scope.game_mode);
    }

    #[test]
    fn environment_text_names_the_line_it_cannot_read() {
        crate::i18n::register();
        let err = parse_env_text("A=1\njust words").unwrap_err();
        assert!(err.contains('2'), "{err}");
        assert!(parse_env_text("=value").is_err());
        assert!(parse_env_text("TWO WORDS=x").is_err());
        assert_eq!(
            parse_env_text("  \n# only a comment").unwrap(),
            EnvText::default()
        );
    }

    #[test]
    fn gamescope_switch_follows_older_settings() {
        let on: Value = serde_json::json!({"gamescope": {"enableUpscaling": true}});
        assert!(bool_at(&on, "gamescope.iroriEnabled"));
        let off: Value =
            serde_json::json!({"gamescope": {"enableUpscaling": true, "iroriEnabled": false}});
        assert!(!bool_at(&off, "gamescope.iroriEnabled"));
        assert!(bool_at(&off, "gamescope.enableUpscaling"));
    }
    use irori_core::AppSettings;

    #[test]
    fn dotted_paths_read_and_write() {
        let mut v = serde_json::json!({"a": {"b": 1}, "c": true});
        assert_eq!(get_path(&v, "a.b"), Some(&Value::from(1)));
        assert!(set_path(&mut v, "a.b", Value::from(2)));
        assert!(set_path(&mut v, "d.e", Value::from("x")));
        assert_eq!(v["d"]["e"], "x");
        assert!(!set_path(&mut v, "c.x", Value::from(1)));
    }

    #[test]
    fn app_settings_round_trip_through_paths() {
        let s = AppSettings::default();
        let s = with_path(&s, "exitToTray", Value::Bool(true)).unwrap();
        assert!(s.exit_to_tray);
        let s = with_path(&s, "iroriUi.fontSize", Value::from(18.0)).unwrap();
        assert_eq!(s.ui.font_size, 18.0);
        let s = with_path(&s, "gamescope.fpsLimiter", Value::from("60")).unwrap();
        assert_eq!(s.game.gamescope.fps_limiter, "60");
        let s = with_path(&s, "steamRuntime", Value::Bool(false)).unwrap();
        assert_eq!(s.game.steam_runtime, None);
        let s = with_path(&s, "steamRuntime", Value::from("umu-sniper")).unwrap();
        assert_eq!(s.game.steam_runtime.as_deref(), Some("umu-sniper"));
        assert!(with_path(&s, "exitToTray", Value::from("yes")).is_err());
    }

    #[test]
    fn writing_the_default_clears_the_override() {
        let defaults = GameSettings::default();
        let effective = GameSettings {
            show_fps: true,
            ..defaults.clone()
        };
        let plan = plan_game_write(&defaults, &effective, "showFps", Value::Bool(false)).unwrap();
        assert_eq!(plan, None);
        let plan = plan_game_write(&defaults, &defaults, "showFps", Value::Bool(true)).unwrap();
        assert_eq!(plan, Some(Value::Bool(true)));
    }

    #[test]
    fn a_game_list_stores_only_its_own_entries() {
        let defaults = GameSettings {
            environment_options: vec![irori_core::EnvVar {
                key: "FOO".into(),
                value: "1".into(),
            }],
            ..Default::default()
        };
        let rows = serde_json::json!([
            {"key": "FOO", "value": "1"},
            {"key": "OWN", "value": "2"},
        ]);
        let plan = plan_game_write(&defaults, &defaults, "enviromentOptions", rows).unwrap();
        assert_eq!(
            plan,
            Some(serde_json::json!([{"key": "OWN", "value": "2"}]))
        );
        // Deleting the inherited row writes a removal.
        let plan = plan_game_write(
            &defaults,
            &defaults,
            "enviromentOptions",
            serde_json::json!([]),
        )
        .unwrap();
        assert_eq!(
            plan,
            Some(serde_json::json!([{"key": "FOO", "iroriRemoved": true}]))
        );
    }

    #[test]
    fn nested_write_overrides_the_parent_object() {
        let defaults = GameSettings::default();
        let plan = plan_game_write(
            &defaults,
            &defaults,
            "gamescope.fpsLimiter",
            Value::from("60"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan["fpsLimiter"], "60");
        assert_eq!(plan["windowType"], "fullscreen");

        let mut overrides = GameSettingsOverrides::default();
        overrides.set("gamescope", plan);
        let effective = overrides.apply(&defaults);
        assert_eq!(effective.gamescope.fps_limiter, "60");
        // Clearing the nested value again returns to the inherited object.
        let back = plan_game_write(
            &defaults,
            &effective,
            "gamescope.fpsLimiter",
            Value::from(""),
        )
        .unwrap();
        assert_eq!(back, None);
    }

    #[test]
    fn explicit_choices_survive_default_changes() {
        let mut defaults = GameSettings::default();
        let mut o = GameSettingsOverrides::default();
        o.set("showFps", Value::Bool(true));
        o.set("enableEsync", Value::Bool(true));
        assert_eq!(
            effective_overrides(&defaults, &o),
            vec!["showFps".to_string(), "enableEsync".to_string()]
        );
        defaults.show_fps = true;
        assert_eq!(effective_overrides(&defaults, &o).len(), 2);
        let choice = explicit_edit(
            &defaults,
            &defaults,
            &o,
            "gamescope.fpsLimiter",
            Value::from("60"),
        )
        .unwrap()
        .unwrap();
        assert!(choice.get("windowType").is_none());
        o.set("gamescope", choice);
        defaults.gamescope.window_type = "borderless".into();
        let game = o.apply(&defaults);
        assert_eq!(game.gamescope.fps_limiter, "60");
        assert_eq!(game.gamescope.window_type, "borderless");
    }

    #[test]
    fn diff_keeps_only_changed_keys() {
        let defaults = GameSettings::default();
        let effective =
            with_path(&defaults, "gamescope.enableUpscaling", Value::Bool(true)).unwrap();
        let o = GameSettingsOverrides::diff(&defaults, &effective);
        assert_eq!(o.0.keys().collect::<Vec<_>>(), vec!["gamescope"]);
    }

    #[test]
    fn text_conversion_validates_kinds() {
        let num = TextKind::Number { min: 5, max: 60 };
        assert_eq!(text_to_value(" 10 ", num), Ok(Value::from(10)));
        assert!(text_to_value("4", num).is_err());
        assert!(text_to_value("ten", num).is_err());
        let digits = TextKind::Digits { max_len: 3 };
        assert_eq!(text_to_value("", digits), Ok(Value::from("")));
        assert_eq!(text_to_value("144", digits), Ok(Value::from("144")));
        assert!(text_to_value("1440", digits).is_err());
        assert!(text_to_value("-1", digits).is_err());
        assert!(text_to_value("0", digits).is_err());
        assert_eq!(value_to_text(Some(&Value::from(7))), "7");
        assert_eq!(value_to_text(None), "");
    }

    #[test]
    fn launcher_args_reject_env_and_command_syntax() {
        assert!(validate_launcher_args("-dx11 -nolauncher").is_ok());
        assert!(validate_launcher_args("--width=1920").is_ok());
        assert!(validate_launcher_args("%command% -dx11").is_err());
        assert!(validate_launcher_args("DXVK_HUD=1").is_err());
    }

    #[test]
    fn discord_ids_are_snowflakes_or_empty() {
        assert!(validate_discord_client_id("").is_ok());
        assert!(validate_discord_client_id(" 1234567890123456789 ").is_ok());
        assert!(validate_discord_client_id("12345").is_err());
        assert!(validate_discord_client_id("12345678901234567x9").is_err());
        assert!(validate_discord_client_id("123456789012345678901").is_err());
    }

    #[test]
    fn session_track_process_requires_empty_or_at_least_three_chars() {
        assert!(validate_session_track_process("").is_ok());
        assert!(validate_session_track_process("   ").is_ok());
        assert!(validate_session_track_process("ab").is_err());
        assert!(validate_session_track_process("  ab ").is_err());
        assert!(validate_session_track_process("java").is_ok());
    }

    #[test]
    fn dll_override_rows_validate_and_normalize() {
        let existing = vec!["dxgi".to_string()];
        assert_eq!(
            validate_dll_override(" nvapi ", "Disabled", &existing, None),
            Ok(("nvapi".into(), "d".into()))
        );
        assert_eq!(
            validate_dll_override("d3d11", "native, builtin", &existing, None),
            Ok(("d3d11".into(), "n,b".into()))
        );
        assert!(validate_dll_override("DXGI.dll", "b", &existing, None).is_err());
        assert!(validate_dll_override("dxgi", "b", &existing, Some(0)).is_ok());
        assert!(validate_dll_override("", "b", &existing, None).is_err());
        assert!(validate_dll_override("a;b", "b", &existing, None).is_err());
        assert!(validate_dll_override("x", "", &existing, None).is_err());
        assert!(validate_dll_override("x", "sometimes", &existing, None).is_err());
    }

    #[test]
    fn env_rows_validate_and_split() {
        let existing = vec!["A".to_string(), "B".to_string()];
        assert_eq!(validate_env_key(" C ", &existing, None), Ok("C".into()));
        assert!(validate_env_key("A", &existing, None).is_err());
        assert_eq!(validate_env_key("A", &existing, Some(0)), Ok("A".into()));
        assert!(validate_env_key("", &existing, None).is_err());
        assert!(validate_env_key("A B", &existing, None).is_err());
        assert_eq!(
            split_assignment("DXVK_HUD=fps", ""),
            ("DXVK_HUD".into(), "fps".into())
        );
        assert_eq!(split_assignment("K", " v "), ("K".into(), "v".into()));
    }

    #[test]
    fn row_edits() {
        let rows = serde_json::json!([{"key": "A"}]);
        let rows = upsert_row(&rows, None, serde_json::json!({"key": "B"}));
        let rows = upsert_row(&rows, Some(0), serde_json::json!({"key": "C"}));
        assert_eq!(rows, serde_json::json!([{"key": "C"}, {"key": "B"}]));
        assert_eq!(remove_row(&rows, 1), serde_json::json!([{"key": "C"}]));
    }
}
