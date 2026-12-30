//! Steam client launch flag helpers and legacy `-steamchina` migration.

use super::AppSettings;

/// Steam client CLI flag that selects Steam China mode.
pub const STEAM_CHINA_FLAG: &str = "-steamchina";

impl AppSettings {
    /// Effective Steam client arguments combining `steam_china` and
    /// `steam_client_args`, avoiding duplicate `-steamchina` flags.
    pub fn effective_steam_client_args(&self, windows_program: bool) -> Vec<String> {
        let mut args =
            irori_core::cmd_spec::split_program_args(windows_program, &self.steam_client_args);
        if self.steam_china
            && !args
                .iter()
                .any(|arg| arg.eq_ignore_ascii_case(STEAM_CHINA_FLAG))
        {
            args.insert(0, STEAM_CHINA_FLAG.to_string());
        }
        args
    }

    /// Migrate a config written before `iroriSteamChina` existed (which stored
    /// `-steamchina` inside `iroriSteamClientArgs`) into `steam_china = true`,
    /// stripping only the `-steamchina` token while preserving other flags and
    /// their quoting.
    pub fn migrate_legacy_steam_china(&mut self) -> bool {
        let parsed = irori_core::cmd_spec::split_args(&self.steam_client_args);
        if !parsed
            .iter()
            .any(|arg| arg.eq_ignore_ascii_case(STEAM_CHINA_FLAG))
        {
            return false;
        }
        self.steam_china = true;
        self.steam_client_args = strip_flag_token(&self.steam_client_args, STEAM_CHINA_FLAG);
        true
    }
}

/// Remove every shell token whose parsed value matches `flag`
/// (ASCII case-insensitive), keeping all remaining tokens verbatim.
fn strip_flag_token(input: &str, flag: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut iter = input.char_indices().peekable();
    while let Some(&(idx, ch)) = iter.peek() {
        if ch.is_whitespace() {
            iter.next();
            continue;
        }
        let start = idx;
        let mut end = input.len();
        let mut quote: Option<char> = None;
        while let Some((pos, c)) = iter.next() {
            match quote {
                Some(q) => {
                    if q == '"' && c == '\\' {
                        if iter.next().is_none() {
                            break;
                        }
                    } else if c == q {
                        quote = None;
                    }
                }
                None => {
                    if c.is_whitespace() {
                        end = pos;
                        break;
                    }
                    if c == '\'' || c == '"' {
                        quote = Some(c);
                    } else if c == '\\' && !cfg!(windows) && iter.next().is_none() {
                        break;
                    }
                }
            }
        }
        if let Some(raw_token) = input.get(start..end) {
            let parsed = irori_core::cmd_spec::split_args(raw_token);
            let is_match = parsed.len() == 1
                && parsed
                    .first()
                    .is_some_and(|tok| tok.eq_ignore_ascii_case(flag));
            if !is_match {
                kept.push(raw_token);
            }
        }
    }
    kept.join(" ")
}
