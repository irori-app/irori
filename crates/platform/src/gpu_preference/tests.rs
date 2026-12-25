use super::*;
use std::collections::BTreeMap;

/// A registry key in memory, names compared without case like Windows.
#[derive(Default)]
struct Memory {
    values: Mutex<BTreeMap<String, String>>,
    fail: Mutex<bool>,
}

impl Memory {
    fn with(values: &[(&str, &str)]) -> Self {
        let m = Self::default();
        for (k, v) in values {
            m.values.lock().insert(k.to_lowercase(), v.to_string());
        }
        m
    }
    fn get(&self, program: &str) -> Option<String> {
        self.values.lock().get(&program.to_lowercase()).cloned()
    }
    fn set(&self, program: &str, value: &str) {
        self.values
            .lock()
            .insert(program.to_lowercase(), value.to_string());
    }
}

impl GpuPreferenceRegistry for Memory {
    fn read(&self, program: &str) -> Result<Option<String>> {
        if *self.fail.lock() {
            anyhow::bail!("access denied");
        }
        Ok(self.get(program))
    }
    fn write(&self, program: &str, value: &str) -> Result<()> {
        if *self.fail.lock() {
            anyhow::bail!("access denied");
        }
        self.set(program, value);
        Ok(())
    }
    fn remove(&self, program: &str) -> Result<()> {
        self.values.lock().remove(&program.to_lowercase());
        Ok(())
    }
}

const HADES: &str = r"C:\Games\Hades\x64\Hades.exe";

fn hades() -> GameId {
    GameId::new(Runner::Legendary, "Min")
}

#[test]
fn values_keep_the_other_pairs() {
    assert_eq!(preference_in("GpuPreference=2;"), Some("2"));
    assert_eq!(
        preference_in("SwapEffectUpgradeEnable=1;gpupreference=1;"),
        Some("1")
    );
    assert_eq!(preference_in("SwapEffectUpgradeEnable=1;"), None);
    assert_eq!(with_preference("", Some("2")), "GpuPreference=2;");
    assert_eq!(
        with_preference("SwapEffectUpgradeEnable=1;AutoHDREnable=2097;", Some("1")),
        "GpuPreference=1;SwapEffectUpgradeEnable=1;AutoHDREnable=2097;"
    );
    assert_eq!(
        with_preference(
            "VRROptimizeEnable=0;GpuPreference=1;SwapEffectUpgradeEnable=1;",
            Some("2")
        ),
        "VRROptimizeEnable=0;GpuPreference=2;SwapEffectUpgradeEnable=1;"
    );
    assert_eq!(
        with_preference("GpuPreference=2;SwapEffectUpgradeEnable=1;", None),
        "SwapEffectUpgradeEnable=1;"
    );
    assert_eq!(with_preference("GpuPreference=2;", None), "");
    // Without the closing `;` Windows also accepts.
    assert_eq!(with_preference("GpuPreference=2;;Odd", None), "Odd;");
}

#[test]
fn settings_values() {
    assert_eq!(
        WindowsGpuPreference::from_setting("highPerformance"),
        Some(WindowsGpuPreference::HighPerformance)
    );
    assert_eq!(
        WindowsGpuPreference::from_setting("auto").unwrap().number(),
        "0"
    );
    assert_eq!(
        WindowsGpuPreference::from_setting("powerSaving")
            .unwrap()
            .number(),
        "1"
    );
    // Empty, or written by a newer Irori: Windows is left alone.
    assert_eq!(WindowsGpuPreference::from_setting(""), None);
    assert_eq!(WindowsGpuPreference::from_setting("npu"), None);
}

#[test]
fn a_value_irori_created_is_removed_when_cleared() {
    let reg = Memory::default();
    let mut journal = Journal::default();
    journal
        .apply(&reg, &hades(), HADES, WindowsGpuPreference::HighPerformance)
        .unwrap();
    assert_eq!(reg.get(HADES).as_deref(), Some("GpuPreference=2;"));
    assert_eq!(journal.entries[0].previous, None);
    journal.restore_game(&reg, &hades()).unwrap();
    assert_eq!(reg.get(HADES), None);
    assert!(journal.entries.is_empty());
}

#[test]
fn the_previous_choice_comes_back() {
    let reg = Memory::with(&[(HADES, "GpuPreference=1;SwapEffectUpgradeEnable=1;")]);
    let mut journal = Journal::default();
    journal
        .apply(&reg, &hades(), HADES, WindowsGpuPreference::HighPerformance)
        .unwrap();
    assert_eq!(
        reg.get(HADES).as_deref(),
        Some("GpuPreference=2;SwapEffectUpgradeEnable=1;")
    );
    // A second launch with another choice keeps what was there first.
    journal
        .apply(
            &reg,
            &hades(),
            &HADES.to_uppercase(),
            WindowsGpuPreference::Auto,
        )
        .unwrap();
    assert_eq!(journal.entries.len(), 1);
    assert_eq!(journal.entries[0].previous.as_deref(), Some("1"));
    assert_eq!(journal.entries[0].written, "0");
    // Windows added a pair meanwhile; it stays.
    reg.set(
        HADES,
        "GpuPreference=0;SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;",
    );
    journal.restore_game(&reg, &hades()).unwrap();
    assert_eq!(
        reg.get(HADES).as_deref(),
        Some("GpuPreference=1;SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;")
    );
}

#[test]
fn other_pairs_survive_removal() {
    let reg = Memory::with(&[(HADES, "SwapEffectUpgradeEnable=1;")]);
    let mut journal = Journal::default();
    journal
        .apply(&reg, &hades(), HADES, WindowsGpuPreference::PowerSaving)
        .unwrap();
    assert_eq!(
        reg.get(HADES).as_deref(),
        Some("GpuPreference=1;SwapEffectUpgradeEnable=1;")
    );
    journal.restore_game(&reg, &hades()).unwrap();
    assert_eq!(
        reg.get(HADES).as_deref(),
        Some("SwapEffectUpgradeEnable=1;")
    );
}

#[test]
fn the_users_own_change_wins() {
    let reg = Memory::default();
    let mut journal = Journal::default();
    journal
        .apply(&reg, &hades(), HADES, WindowsGpuPreference::HighPerformance)
        .unwrap();
    reg.set(HADES, "GpuPreference=1;");
    journal.restore_game(&reg, &hades()).unwrap();
    assert_eq!(reg.get(HADES).as_deref(), Some("GpuPreference=1;"));
    assert!(journal.entries.is_empty());
}

#[test]
fn only_the_games_programs_are_touched() {
    let other = r"C:\Games\Other\Other.exe";
    let reg = Memory::with(&[(other, "GpuPreference=2;")]);
    let mut journal = Journal::default();
    journal
        .apply(&reg, &hades(), HADES, WindowsGpuPreference::PowerSaving)
        .unwrap();
    // The game now starts another program: the old one is restored.
    let new = r"C:\Games\Hades\x86\Hades.exe";
    journal
        .apply(&reg, &hades(), new, WindowsGpuPreference::PowerSaving)
        .unwrap();
    assert_eq!(reg.get(HADES), None);
    assert_eq!(reg.get(new).as_deref(), Some("GpuPreference=1;"));
    assert_eq!(reg.get(other).as_deref(), Some("GpuPreference=2;"));
    assert_eq!(journal.entries.len(), 1);
    journal
        .restore_game(&reg, &GameId::new(Runner::Gog, "1"))
        .unwrap();
    assert_eq!(journal.entries.len(), 1);
}

#[test]
fn reconcile_follows_the_settings() {
    let reg = Memory::default();
    let mut journal = Journal::default();
    journal
        .apply(&reg, &hades(), HADES, WindowsGpuPreference::HighPerformance)
        .unwrap();
    let celeste = GameId::new(Runner::Gog, "1");
    let celeste_exe = r"D:\Celeste\Celeste.exe";
    journal
        .apply(
            &reg,
            &celeste,
            celeste_exe,
            WindowsGpuPreference::PowerSaving,
        )
        .unwrap();

    // Hades changed to "auto", Celeste cleared.
    journal
        .reconcile(
            &reg,
            |id| (*id == hades()).then_some(WindowsGpuPreference::Auto),
            |_| true,
        )
        .unwrap();
    assert_eq!(reg.get(HADES).as_deref(), Some("GpuPreference=0;"));
    assert_eq!(reg.get(celeste_exe), None);
    assert_eq!(journal.entries.len(), 1);
    assert_eq!(journal.entries[0].written, "0");

    // Uninstalled: the program is gone.
    journal
        .reconcile(&reg, |_| Some(WindowsGpuPreference::Auto), |_| false)
        .unwrap();
    assert_eq!(reg.get(HADES), None);
    assert!(journal.entries.is_empty());
}

#[test]
fn a_failed_restore_is_tried_again() {
    let reg = Memory::default();
    let mut journal = Journal::default();
    journal
        .apply(&reg, &hades(), HADES, WindowsGpuPreference::HighPerformance)
        .unwrap();
    *reg.fail.lock() = true;
    assert!(journal.restore_game(&reg, &hades()).is_err());
    assert_eq!(journal.entries.len(), 1);
    *reg.fail.lock() = false;
    journal.reconcile(&reg, |_| None, |_| true).unwrap();
    assert_eq!(reg.get(HADES), None);
    assert!(journal.entries.is_empty());
}

#[test]
fn journal_reads_files_from_newer_versions() {
    let journal: Journal = serde_json::from_str(
        r#"{"entries": [{"runner": "legendary", "appName": "Min",
            "program": "C:\\Games\\Hades.exe", "written": "2", "extra": 1}],
            "future": true}"#,
    )
    .unwrap();
    assert_eq!(journal.entries[0].previous, None);
    assert_eq!(journal.entries[0].game(), hades());
    let back: Journal = serde_json::from_value(serde_json::to_value(&journal).unwrap()).unwrap();
    assert_eq!(back, journal);
}

#[test]
fn the_program_comes_from_the_launch_command() {
    let folder = r"C:\Games\Hades";
    let direct = CommandSpec::new(HADES);
    assert_eq!(game_program(&direct, folder).as_deref(), Some(HADES));
    // Folder spelled differently, with a trailing separator.
    assert_eq!(
        game_program(&direct, r"c:/games/hades/").as_deref(),
        Some(HADES)
    );
    // A wrapper in front of the game.
    let wrapped = CommandSpec::new(r"C:\Tools\wrapper.exe").args([HADES, "-dx12"]);
    assert_eq!(game_program(&wrapped, folder).as_deref(), Some(HADES));
    // Relative to the command's folder.
    let relative = CommandSpec::new(r"x64\Hades.exe").cwd(folder);
    assert_eq!(
        game_program(&relative, folder).as_deref(),
        Some(r"C:\Games\Hades\x64\Hades.exe")
    );
    // A store client or a sibling folder is never the game.
    assert_eq!(
        game_program(&CommandSpec::new(r"C:\Steam\steam.exe"), folder),
        None
    );
    assert_eq!(
        game_program(&CommandSpec::new(r"C:\Games\Hades2\Hades.exe"), folder),
        None
    );
    assert_eq!(
        game_program(&CommandSpec::new(r"C:\Games\Hades\start.bat"), folder),
        None
    );
    assert_eq!(game_program(&direct, ""), None);
}
