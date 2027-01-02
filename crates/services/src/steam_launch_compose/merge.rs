//! Surgical merger for Steam `localconfig.vdf` Launch Options.
//!
//! Replaces or strips only Irori-managed environment variables, wrappers
//! (`gamescope ... --`, `gamemoderun`, `mako-launch`, `mangohud`), and
//! `WINEDLLOVERRIDES` / `DXVK_CONFIG` entries while preserving every custom
//! environment variable, wrapper, DLL override, and post-`%command%` flag the
//! user typed directly in Steam.

use std::collections::BTreeSet;
use std::path::Path;

use irori_settings_schema::GameSettings;

use super::{SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchFeature, format_env_token};

pub(super) struct WrapperChainInput<'a> {
    pub game: &'a GameSettings,
    pub effective_game: &'a GameSettings,
    pub is_linux: bool,
    pub is_per_game: bool,
    pub gamescope_on: bool,
    pub mangohud_active_in_gamescope: bool,
    pub has_gamemode_bin: bool,
    pub mako_wrapper: Option<String>,
    pub mangohud_wrapper: Vec<String>,
}

pub(super) fn append_canonical_wrappers(
    input: WrapperChainInput<'_>,
    wrappers: &mut Vec<String>,
    features: &mut Vec<SteamLaunchFeature>,
) -> Vec<Vec<String>> {
    if input.gamescope_on {
        wrappers.push("gamescope".into());
        wrappers.extend(irori_runtime::wrappers::gamescope_args(
            &input.effective_game.gamescope,
            input.mangohud_active_in_gamescope,
            true,
        ));
        features.push(SteamLaunchFeature::Gamescope);
    }
    let mut argvs = Vec::new();
    let mut user_has_mangohud = false;
    let mut user_has_gamemode = false;
    if input.is_per_game {
        for w in &input.game.wrapper_options {
            let argv = irori_runtime::wrappers::parse_wrapper_argv(w);
            if argv.is_empty() {
                continue;
            }
            if let Some(base) = argv
                .first()
                .and_then(|exe| Path::new(exe).file_name())
                .and_then(|n| n.to_str())
            {
                if base == "mangohud" {
                    user_has_mangohud = true;
                } else if base == "gamemoderun" {
                    user_has_gamemode = true;
                }
            }
            let quoted: Vec<String> = argv
                .into_iter()
                .map(|tok| irori_runtime::wrappers::shell_join(&[tok]))
                .collect();
            wrappers.extend(quoted.iter().cloned());
            argvs.push(quoted);
        }
    }
    if input.is_linux
        && input.is_per_game
        && input.game.use_game_mode
        && input.has_gamemode_bin
        && !user_has_gamemode
    {
        wrappers.push("gamemoderun".into());
        features.push(SteamLaunchFeature::GameMode);
    }
    if let Some(mako) = input.mako_wrapper {
        wrappers.push(mako);
    }
    if !user_has_mangohud {
        wrappers.extend(input.mangohud_wrapper);
    }
    argvs
}

const COMMAND_TOKEN: &str = "%command%";

/// Exact Irori-managed environment variable keys (prefix families `AFMF_`,
/// `MAKO_`, `LSFGVK_`, `NVPRESENT_` are handled by `is_managed_env_key`).
const MANAGED_ENV_KEYS: &[&str] = &[
    "SDL_GAMECONTROLLERCONFIG_FILE",
    "ENABLE_VKBASALT",
    "VKBASALT_CONFIG_FILE",
    "VK_ADD_IMPLICIT_LAYER_PATH",
    "MANGOHUD",
    "MANGOHUD_DLSYM",
    "MANGOHUD_CONFIGFILE",
    "MANGOHUD_PRESETSFILE",
    "DISABLE_MANGOHUD",
    "MTL_HUD_ENABLED",
    "MTL_HUD_ALIGNMENT",
    "DXVK_FRAME_RATE",
    "VKD3D_FRAME_RATE",
    "WINE_FULLSCREEN_FSR",
    "WINE_FULLSCREEN_FSR_STRENGTH",
    "PROTON_ENABLE_WAYLAND",
    "PROTON_ENABLE_HDR",
    "PROTON_DLSS_UPGRADE",
    "PROTON_DLSS_INDICATOR",
    "PROTON_FSR4_UPGRADE",
    "PROTON_FSR4_RDNA3_UPGRADE",
    "PROTON_MLFG_UPGRADE",
    "PROTON_XESS_UPGRADE",
    "PROTON_ENABLE_NVAPI",
    "DXVK_NVAPI_VKREFLEX",
    "DRI_PRIME",
    "MESA_VK_DEVICE_SELECT",
    "__NV_PRIME_RENDER_OFFLOAD",
    "__VK_LAYER_NV_optimus",
    "__GLX_VENDOR_LIBRARY_NAME",
    "ENABLE_LAYER_MESA_ANTI_LAG",
    "mesa_glthread",
];

fn is_managed_env_key(key: &str) -> bool {
    MANAGED_ENV_KEYS.contains(&key)
        || key.starts_with("AFMF_")
        || key.starts_with("MAKO_")
        || key.starts_with("LSFGVK_")
        || key.starts_with("NVPRESENT_")
}

#[derive(Debug, Clone)]
struct Word<'a> {
    raw: &'a str,
}

/// Split a shell command line into raw words while preserving quoting.
fn split_shell_words(line: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            let b = bytes[i];
            match (quote, b) {
                (None, b) if b.is_ascii_whitespace() => break,
                (None, b'\'' | b'"') => {
                    quote = Some(b);
                    i += 1;
                }
                (Some(q), b) if b == q => {
                    quote = None;
                    i += 1;
                }
                (Some(b'"') | None, b'\\') => {
                    i += usize::from(i + 1 < bytes.len()) + 1;
                }
                _ => i += 1,
            }
        }
        out.push(Word {
            raw: line.get(start..i).unwrap_or(""),
        });
    }
    out
}

/// Parse `NAME=VALUE` at the start of a command line, returning `(NAME, unquoted_value)`.
fn parse_assignment(word: &str) -> Option<(&str, String)> {
    let (name, val) = word.split_once('=')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((name, unquote(val)))
}

fn unquote(word: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (q, '\\') if q != Some('\'') => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn norm_dll(name: &str) -> String {
    let trimmed = name.trim().to_ascii_lowercase();
    trimmed
        .strip_suffix(".dll")
        .map(str::to_owned)
        .unwrap_or(trimmed)
}

fn strip_dll_entries(value: &str, remove: &BTreeSet<String>) -> String {
    value
        .split(';')
        .filter_map(|entry| {
            let entry = entry.trim();
            if entry.is_empty() {
                return None;
            }
            let (names, mode) = match entry.split_once('=') {
                Some((n, m)) => (n, Some(m)),
                None => (entry, None),
            };
            let kept: Vec<&str> = names
                .split(',')
                .map(str::trim)
                .filter(|d| !d.is_empty() && !remove.contains(&norm_dll(d)))
                .collect();
            (!kept.is_empty()).then(|| match mode {
                Some(m) => format!("{}={m}", kept.join(",")),
                None => kept.join(","),
            })
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn strip_dxvk_fps_entries(value: &str) -> String {
    value
        .split(';')
        .map(str::trim)
        .filter(|entry| {
            if entry.is_empty() {
                return false;
            }
            let key = entry.split('=').next().unwrap_or("").trim();
            !key.eq_ignore_ascii_case("d3d9.maxFrameRate")
                && !key.eq_ignore_ascii_case("dxgi.maxFrameRate")
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn is_wrapper_basename(token: &str, names: &[&str]) -> bool {
    let unquoted = unquote(token);
    let base = Path::new(&unquoted)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&unquoted);
    names.contains(&base)
}

/// Merge Irori's composed Steam Launch Options into `existing` (the current
/// `LaunchOptions` stored in Steam's `localconfig.vdf`).
///
/// Replaces or removes only Irori-managed env vars, wrappers, and DLL overrides
/// while keeping custom user env vars, custom wrappers, custom DLL overrides,
/// and user arguments after `%command%`. Returns `None` when the resulting
/// line is empty so Steam's `LaunchOptions` key can be cleared cleanly.
pub(super) fn merge_into_steam_line(
    existing: Option<&str>,
    comp: &SteamLaunchComposition,
    extras: &SteamGameLaunchExtras,
) -> Option<String> {
    let existing = existing.map(str::trim).unwrap_or("");
    let words = split_shell_words(existing);

    let cmd_idx = words.iter().position(|w| w.raw == COMMAND_TOKEN);

    // Split existing line into: pre-command env assignments, pre-command
    // wrappers, and post-command arguments. When `%command%` is absent, Steam
    // treats the whole line as post-command game arguments.
    let mut user_env: Vec<String> = Vec::new();
    let mut user_winedll: Option<String> = None;
    let mut user_dxvk_config: Option<String> = None;
    let mut user_wrappers: Vec<String> = Vec::new();
    let mut post_args: Vec<String> = Vec::new();

    if let Some(ci) = cmd_idx {
        let mut idx = 0;
        while idx < ci {
            if let Some((key, val)) = parse_assignment(words[idx].raw) {
                if key.eq_ignore_ascii_case("WINEDLLOVERRIDES") {
                    user_winedll = Some(val);
                } else if key == "DXVK_CONFIG" {
                    let stripped = strip_dxvk_fps_entries(&val);
                    if !stripped.is_empty() {
                        user_dxvk_config = Some(stripped);
                    }
                } else if !is_managed_env_key(key) && !comp.env_vars.iter().any(|(k, _)| k == key) {
                    user_env.push(words[idx].raw.to_string());
                }
                idx += 1;
            } else {
                break;
            }
        }
        // Remaining tokens before `%command%` are wrappers.
        while idx < ci {
            let tok = words[idx].raw;
            if is_wrapper_basename(tok, &["gamescope"]) {
                // Skip everything through the matching `--` delimiter (or up to `%command%`).
                idx += 1;
                while idx < ci {
                    let is_delim = words[idx].raw == "--";
                    idx += 1;
                    if is_delim {
                        break;
                    }
                }
            } else if idx + 1 < ci && words[idx + 1].raw == "--steam-next-hud" {
                idx += 2;
            } else if is_wrapper_basename(tok, &["gamemoderun", "mako-launch", "mako-run"]) {
                idx += 1;
            } else if is_wrapper_basename(tok, &["mangohud"]) {
                idx += 1;
                if idx < ci && words[idx].raw == "--dlsym" {
                    idx += 1;
                }
            } else {
                user_wrappers.push(tok.to_string());
                idx += 1;
            }
        }
        for w in &words[ci + 1..] {
            post_args.push(w.raw.to_string());
        }
    } else {
        for w in &words {
            post_args.push(w.raw.to_string());
        }
    }

    // Build merged `WINEDLLOVERRIDES`: strip active + inactive managed DLLs
    // from existing user value, then add active managed DLLs (`<dll>=n,b`).
    let mut strip_set: BTreeSet<String> = BTreeSet::new();
    for dll in &comp.dll_overrides {
        let n = norm_dll(dll);
        if !n.is_empty() {
            strip_set.insert(n);
        }
    }
    for dll in &extras.inactive_dll_overrides {
        let n = norm_dll(dll);
        if !n.is_empty() {
            strip_set.insert(n);
        }
    }
    let cleaned_winedll = user_winedll
        .as_deref()
        .map(|v| strip_dll_entries(v, &strip_set))
        .unwrap_or_default();
    let final_winedll = if comp.dll_overrides.is_empty() {
        cleaned_winedll
    } else {
        let add: Vec<(&str, &str)> = comp
            .dll_overrides
            .iter()
            .map(|d| (d.as_str(), "n,b"))
            .collect();
        irori_runtime::env::add_dll_overrides(
            (!cleaned_winedll.is_empty()).then_some(cleaned_winedll.as_str()),
            &add,
        )
    };

    // Merge `DXVK_CONFIG` if both user entries and Irori FPS cap entries exist.
    let mut irori_dxvk_config: Option<&str> = None;
    let mut irori_env_tokens: Vec<String> = Vec::new();
    for (k, v) in &comp.env_vars {
        if k == "DXVK_CONFIG" {
            irori_dxvk_config = Some(v.as_str());
        } else {
            irori_env_tokens.push(format_env_token(k, v));
        }
    }
    let final_dxvk_config = match (user_dxvk_config.as_deref(), irori_dxvk_config) {
        (Some(u), Some(i)) => Some(format!("{u};{i}")),
        (Some(u), None) => Some(u.to_string()),
        (None, Some(i)) => Some(i.to_string()),
        (None, None) => None,
    };

    // Merge post-`%command%` args without duplicating existing entries.
    for arg in &comp.trailing_args {
        if !post_args.iter().any(|existing_arg| existing_arg == arg) {
            post_args.push(arg.clone());
        }
    }

    // Deduplicate user-configured Irori wrappers already emitted in
    // `comp.wrappers` so repeated Save to Steam runs stay idempotent while
    // keeping custom Steam-only wrappers.
    for seq in &comp.user_wrapper_argvs {
        if seq.is_empty() {
            continue;
        }
        let mut i: usize = 0;
        while let Some(window) = i
            .checked_add(seq.len())
            .and_then(|end| user_wrappers.get(i..end))
        {
            if window == seq.as_slice() {
                user_wrappers.drain(i..i + seq.len());
            } else {
                i += 1;
            }
        }
    }

    let mut prefix_tokens: Vec<String> = Vec::new();
    prefix_tokens.extend(user_env);
    if !final_winedll.is_empty() {
        prefix_tokens.push(format_env_token("WINEDLLOVERRIDES", &final_winedll));
    }
    if let Some(dxvk_cfg) = final_dxvk_config {
        prefix_tokens.push(format_env_token("DXVK_CONFIG", &dxvk_cfg));
    }
    prefix_tokens.extend(irori_env_tokens);
    prefix_tokens.extend(comp.wrappers.iter().cloned());
    prefix_tokens.extend(user_wrappers);

    if prefix_tokens.is_empty() {
        return (!post_args.is_empty()).then(|| post_args.join(" "));
    }

    prefix_tokens.push(COMMAND_TOKEN.to_string());
    prefix_tokens.extend(post_args);
    Some(prefix_tokens.join(" "))
}

/// Only a matching receipt proves which text Irori may replace.
/// Ambiguous shell syntax and destructive edits require manual review.
#[derive(Debug, PartialEq, Eq)]
pub enum SteamProposal {
    Current,
    Apply(Option<String>),
    Review(Option<String>),
}

pub fn propose_steam_line(
    state: &irori_settings_schema::steam_sync::LaunchOptionsState,
    comp: &SteamLaunchComposition,
    extras: &SteamGameLaunchExtras,
) -> SteamProposal {
    let original = state.original();
    let changed_externally = state
        .record
        .as_ref()
        .is_some_and(|r| r.applied != state.line);
    let Some(_) = comp.command else {
        return if original == state.line.as_deref() {
            SteamProposal::Current
        } else {
            SteamProposal::Apply(original.map(str::to_string))
        };
    };
    let text = original.unwrap_or_default();
    let candidate = merge_into_steam_line(original, comp, extras);
    if candidate == state.line {
        return SteamProposal::Current;
    }
    let words = split_shell_words(text);
    let complex = text.contains([';', '|', '&', '>', '<', '`', '$', '\n', '\\'])
        || text.matches(COMMAND_TOKEN).count() > 1
        || text.matches(COMMAND_TOKEN).count()
            != words.iter().filter(|w| w.raw == COMMAND_TOKEN).count()
        || !text.matches('"').count().is_multiple_of(2)
        || !text.matches('\'').count().is_multiple_of(2);
    // Compare the baseline with what the composer would keep. This also
    // catches collisions with custom env keys, DLLs and wrapper arguments.
    let collisions = words
        .iter()
        .take_while(|w| w.raw != COMMAND_TOKEN)
        .any(|word| {
            parse_assignment(word.raw).is_some_and(|(key, _)| {
                comp.env_vars.iter().any(|(k, _)| k == key)
                    || (key.eq_ignore_ascii_case("WINEDLLOVERRIDES")
                        && !comp.dll_overrides.is_empty())
            })
        });
    let destructive = !text.is_empty()
        && merge_into_steam_line(original, &Default::default(), extras).as_deref() != original;
    if complex || changed_externally || (state.record.is_none() && (collisions || destructive)) {
        SteamProposal::Review(candidate)
    } else {
        SteamProposal::Apply(candidate)
    }
}
