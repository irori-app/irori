//! Reversible edits of Steam options outside Irori's managed composer.
//! The current line is the source of truth, including manual edits.
use crate::FieldSpec;
use gpui_kit::SharedString;
use irori_runtime::steam_launch_options::{variable, with_variable};
use irori_services_userdata::search::fold;
use irori_ui::i18n::t;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Fps,
    Log,
    WineD3d,
    NoFsync,
    NoNtsync,
}

impl Command {
    const ALL: [Self; 5] = [
        Self::Fps,
        Self::Log,
        Self::WineD3d,
        Self::NoFsync,
        Self::NoNtsync,
    ];

    fn assignment(self) -> (&'static str, &'static str) {
        match self {
            Self::Fps => ("DXVK_HUD", "fps,frametimes"),
            Self::Log => ("PROTON_LOG", "1"),
            Self::WineD3d => ("PROTON_USE_WINED3D", "1"),
            Self::NoFsync => ("PROTON_NO_FSYNC", "1"),
            Self::NoNtsync => ("PROTON_NO_NTSYNC", "1"),
        }
    }

    /// None reserves nonstandard values, duplicate keys and embedded Steam
    /// placeholders for manual editing. Never replace a custom assignment.
    fn checked(self, line: &str) -> Option<bool> {
        let (key, value) = self.assignment();
        // A quoted or nested placeholder is not a Steam command token.
        // Ask the existing shell parser whether it sees a leading variable.
        if line.contains("%command%")
            && (line.matches("%command%").count() != 1
                || variable(&format!("{key}=1 {line}"), key).is_none())
        {
            return None;
        }
        let current = variable(line, key);
        if line.matches(&format!("{key}=")).count() != usize::from(current.is_some()) {
            return None;
        }
        match current {
            Some(v) => (v == value).then_some(true),
            None => {
                // WineD3D replaces DXVK for D3D9-11, so do not offer a
                // nonfunctional HUD. Existing choices can always be removed.
                let conflict = match self {
                    Self::WineD3d => line.contains("DXVK_HUD="),
                    Self::Fps => variable(line, "PROTON_USE_WINED3D").is_some_and(|v| v != "0"),
                    _ => false,
                };
                (!conflict).then_some(false)
            }
        }
    }

    pub fn edit_variable(self, line: &str, enabled: bool) -> Option<String> {
        if self.checked(line)? == enabled {
            return None;
        }
        let (name, value) = self.assignment();
        let next = with_variable(line, name, enabled.then_some(value));
        // An embedded placeholder in e.g. a quoted shell script isn't a
        // standalone token. Refuse an edit that would introduce a second one.
        (next.matches("%command%").count() <= 1).then_some(next)
    }
}

pub fn change(current: Option<&str>, typed: &str) -> Option<Option<String>> {
    let typed = typed.trim();
    let wanted = (!typed.is_empty()).then(|| typed.to_string());
    (wanted.as_deref() != current).then_some(wanted)
}

impl Command {
    fn label(self) -> SharedString {
        match self {
            Self::Fps => t("settings.steam_launch.quick.fps"),
            Self::Log => t("settings.steam_launch.quick.log"),
            Self::WineD3d => t("settings.steam_launch.quick.opengl"),
            Self::NoFsync => t("settings.steam_launch.quick.fsync"),
            Self::NoNtsync => t("settings.steam_launch.quick.ntsync"),
        }
    }
}

fn matches(query: &str, label: &str, terms: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let text = fold(&format!("{label} {terms}"));
    query.split_whitespace().all(|word| text.contains(word))
}

type OptionRow = (Command, &'static str, SharedString, String, Option<bool>);
pub fn options(filter: &str, line: &str) -> Vec<OptionRow> {
    let mut result = Vec::new();
    for cmd in Command::ALL {
        let (key, value) = cmd.assignment();
        let token = format!("{key}={value}");
        let label = cmd.label();
        if !matches(filter, &label, &token) {
            continue;
        }
        let checked = cmd.checked(line);
        let help = if checked.is_none() {
            format!("{token} · {}", t("settings.steam_launch.quick.conflict"))
        } else {
            token
        };
        result.push((cmd, key, label, help, checked));
    }
    result
}

pub fn settings(filter: &str, proton: bool) -> Vec<(&'static FieldSpec, &'static str)> {
    let mut result = Vec::new();
    for (path, token) in [
        ("useGameMode", "gamemoderun"),
        ("enableWineWayland", "PROTON_ENABLE_WAYLAND"),
        ("enableHDR", "PROTON_ENABLE_HDR"),
        ("iroriDlssUpgrade", "PROTON_DLSS_UPGRADE"),
        ("iroriFsr4Upgrade", "PROTON_FSR4_UPGRADE"),
        ("iroriXessUpgrade", "PROTON_XESS_UPGRADE"),
    ] {
        if crate::form_rules::is_proton_only_gpu_field(path) && !proton {
            continue;
        }
        let Some(spec) = crate::find(path) else {
            continue;
        };
        let label = spec.label_text();
        let help = spec.tooltip_text();
        if !matches(filter, &label, &format!("{token} {help}")) {
            continue;
        }
        result.push((spec, token));
    }
    result
}

pub fn links(filter: &str) -> Vec<&'static FieldSpec> {
    let mut result = Vec::new();
    for (path, keyword) in [
        ("panel.performance-hud", "MangoHud"),
        ("gamescope.iroriEnabled", "gamescope"),
    ] {
        let Some(spec) = crate::find(path) else {
            continue;
        };
        if !matches(filter, &spec.label_text(), keyword) {
            continue;
        }
        result.push(spec);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::Command::{self, *};
    use super::{fold, links, options, settings};

    #[test]
    fn native_games_hide_proton_settings_and_search_understands_tokens() {
        assert_eq!(settings("", false).len(), 1);
        assert_eq!(settings("", false)[0].0.path, "useGameMode");
        assert_eq!(settings("", true).len(), 6);
        assert_eq!(
            settings(&fold("PROTON_ENABLE_HDR"), true)[0].0.path,
            "enableHDR"
        );
        assert!(settings("wayland", false).is_empty());
        assert_eq!(options(&fold("PROTON_LOG"), "")[0].0, Log);
        assert_eq!(options(&fold("frametimes"), "")[0].0, Fps);
        assert_eq!(links("mangohud")[0].path, "panel.performance-hud");
        assert_eq!(links("gamescope")[0].path, "gamescope.iroriEnabled");
    }

    #[test]
    fn reversible_even_with_unicode_quotes_and_wrappers() {
        for original in [
            "",
            r#"-novid -name "João da Silva""#,
            r#"LANG=pt_BR.UTF-8 CUSTOM='x y' gamescope -f -- gamemoderun %command% --foo="a b""#,
            r#"WINEDLLOVERRIDES="dxgi=n,b;dinput8=n" my-wrapper %command% -测试"#,
        ] {
            for cmd in Command::ALL {
                let added = cmd.edit_variable(original, true).unwrap();
                assert_eq!(added.matches("%command%").count(), 1);
                assert_eq!(cmd.checked(&added), Some(true));
                assert_eq!(cmd.edit_variable(&added, true), None);
                assert_eq!(cmd.edit_variable(&added, false).as_deref(), Some(original));
            }
        }
    }

    #[test]
    fn protects_custom_values_duplicate_assignments_and_nested_commands() {
        for line in [
            "PROTON_LOG=0 %command%",
            "PROTON_LOG=1 PROTON_LOG=0 %command%",
            "PROTON_LOG=+timestamp %command%",
            "env PROTON_LOG=1 %command%",
            "%command% -arg PROTON_LOG=1",
            "PROTON_LOG=1",
            "%command% %command%",
            "sh -c 'run %command% now'",
            "foo%command%",
            r#""%command%" -args"#,
        ] {
            assert_eq!(Log.checked(line), None, "{line}");
            assert_eq!(Log.edit_variable(line, true), None, "{line}");
            assert_eq!(Log.edit_variable(line, false), None, "{line}");
        }
        assert_eq!(Fps.edit_variable("DXVK_HUD=full %command%", true), None);
        assert_eq!(
            Log.edit_variable("PROTON_LOG='1' %command% -foo", false)
                .as_deref(),
            Some("-foo")
        );
    }

    #[test]
    fn combine_without_replacing_other_settings() {
        let initial = "DXVK_HUD=full %command% -novid";
        let with_log = Log.edit_variable(initial, true).unwrap();
        let both = NoFsync.edit_variable(&with_log, true).unwrap();
        assert_eq!(
            Log.edit_variable(&both, false),
            NoFsync.edit_variable(initial, true)
        );
        assert_eq!(WineD3d.checked(initial), None);
        assert_eq!(Fps.checked("PROTON_USE_WINED3D=1 %command%"), None);
        assert_eq!(Fps.checked("PROTON_USE_WINED3D=0 %command%"), Some(false));
    }
}
