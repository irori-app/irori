//! Choice list and slider serialization helpers for the settings form.

use irori_core::settings::WineInstallation;
use irori_core::{GameInfo, InstallPlatform, Runner};
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::registry::{self, ChoiceOption, CustomKind, FieldKind, FieldSection, FieldSpec};

use super::ChoiceItem;

/// Select items of a choice field, labelled in the interface language.
pub(super) fn choice_items(options: &[ChoiceOption]) -> Vec<ChoiceItem> {
    options
        .iter()
        .map(|o| ChoiceItem::new(o.value.key(), o.label.text()))
        .collect()
}

/// "Hide nothing", every card a game may hide (never one showing a display:
/// the same rule the launch keeps, `gpu_hide::plan`), and the chosen card
/// even when it can't be hidden now, so the choice stays visible.
pub(super) fn hide_gpu_items(
    adapters: Option<&[irori_services::gpu_hide::Adapter]>,
    current: &str,
) -> Vec<ChoiceItem> {
    use irori_services::gpu_hide::{Plan, plan};
    let mut items = vec![ChoiceItem::new("", t("settings.hide_gpu.none"))];
    let all = adapters.unwrap_or_default();
    items.extend(
        all.iter()
            .filter(|a| matches!(plan(&a.instance_id, all), Plan::Hide(_)))
            .map(|a| ChoiceItem::new(a.instance_id.clone(), a.name.clone())),
    );
    if !current.is_empty() && !items.iter().any(|i| i.key.as_ref() == current) {
        let name = all
            .iter()
            .find(|a| a.instance_id.eq_ignore_ascii_case(current))
            .map_or(current, |a| a.name.as_str());
        let label = if adapters.is_some() {
            t_args("settings.hide_gpu.unavailable", &[("name", name)])
        } else {
            name.to_string().into()
        };
        items.push(ChoiceItem::new(current.to_string(), label));
    }
    items
}

/// A slider's value as stored: percentages are whole numbers, sizes are not.
pub(super) fn slider_json(path: &str, v: f32) -> Value {
    match registry::find(path).map(|f| f.kind) {
        Some(FieldKind::Custom(CustomKind::Percent)) => {
            Value::from(v.round().clamp(0., 100.) as u64)
        }
        _ => Value::from(v as f64),
    }
}

/// Whether a Wine or GPU field is a no-op for the game's selected build
/// (Wine-only DXVK/VKD3D/system-libs controls under Proton, or Proton-only
/// umu/SDL/upscaler-upgrade controls under plain Wine).
pub(super) fn hidden_for_wine_kind(spec: &FieldSpec, wine: &WineInstallation) -> bool {
    if !wine.is_set() {
        return false;
    }
    if spec.section == FieldSection::Wine {
        let wine_only = matches!(
            spec.path,
            "autoInstallDxvk"
                | "autoInstallVkd3d"
                | "iroriDxvkVersion"
                | "iroriVkd3dVersion"
                | "preferSystemLibs"
        );
        let proton_only = matches!(
            spec.path,
            "disableUMU" | "iroriUmuId" | "panel.umu" | "iroriProtonPreferSdl"
        );
        return if wine.is_proton() {
            wine_only
        } else {
            proton_only
        };
    }
    if spec.section == FieldSection::Gpu && !wine.is_proton() {
        return matches!(
            spec.path,
            "iroriDlssUpgrade" | "iroriDlssIndicator" | "iroriFsr4Upgrade" | "iroriXessUpgrade"
        );
    }
    false
}

/// Progressive disclosure for child display/upscaler/umu rows whose parent toggle is off.
pub(super) fn hidden_for_parent_off(path: &str, snapshot: &Value) -> bool {
    let is_on = |k: &str| crate::value::bool_at(snapshot, k);
    match path {
        "enableHDR" => !is_on("enableWineWayland"),
        "maxSharpness" => !is_on("enableFSR"),
        "iroriDlssIndicator" => !is_on("iroriDlssUpgrade"),
        // `disableUMU` is inverted in the UI: true means umu automatic fixes are OFF.
        "iroriUmuId" | "panel.umu" => is_on("disableUMU"),
        _ => false,
    }
}

/// Proton/DXVK-only fields that are a no-op on native Linux builds (including
/// native Linux Steam games).
fn is_proton_only_gpu_field(path: &str) -> bool {
    matches!(
        path,
        "enableWineWayland"
            | "enableHDR"
            | "enableFSR"
            | "maxSharpness"
            | "iroriDlssUpgrade"
            | "iroriDlssIndicator"
            | "iroriFsr4Upgrade"
            | "iroriXessUpgrade"
            | "iroriNvidiaReflex"
    )
}

/// Whether a per-game field is inapplicable to the game's wine/native/runner
/// context during search. Unlike [`hidden_for_game_context`], keeps child
/// fields whose parent toggle is currently off searchable so users can discover
/// dependent features like HDR or Sharpness.
pub(super) fn hidden_for_search_context(
    spec: &FieldSpec,
    runner: Runner,
    native_game: bool,
    wine: &WineInstallation,
) -> bool {
    let wine_mismatch = if runner == Runner::Steam {
        native_game && is_proton_only_gpu_field(spec.path)
    } else {
        hidden_for_wine_kind(spec, wine) || (native_game && is_proton_only_gpu_field(spec.path))
    };
    wine_mismatch || hidden_for_launch_runner(spec, runner)
}

/// Whether a per-game field should be hidden by wine build kind, runner, or
/// an inactive parent toggle (when not explicitly overridden).
pub(super) fn hidden_for_game_context(
    spec: &FieldSpec,
    runner: Runner,
    native_game: bool,
    wine: &WineInstallation,
    snapshot: &Value,
) -> bool {
    hidden_for_search_context(spec, runner, native_game, wine)
        || hidden_for_parent_off(spec.path, snapshot)
}

/// Whether `game` can use store-managed cloud saves on this host.
pub(super) fn game_supports_cloud_saves(
    runner: Runner,
    game: Option<&GameInfo>,
    store_supports: bool,
) -> bool {
    game.is_some_and(|g| {
        store_supports
            && g.cloud_save_enabled
            && !(runner == Runner::Gog && g.installed_platform() == Some(InstallPlatform::Linux))
    })
}

/// Hide irrelevant store cloud-save controls (Epic `savesPath` on non-Epic
/// games, GOG `gogSaves` on non-GOG games, or all store cloud-sync controls on
/// stores/games without cloud saves) and Ludusavi fields when backups do not
/// apply to the game.
pub(super) fn hidden_for_saves_context(
    spec: &FieldSpec,
    runner: Runner,
    supports_cloud_saves: bool,
    offers_save_backups: bool,
) -> bool {
    if spec.section != FieldSection::CloudSaves {
        return false;
    }
    match spec.path {
        "autoSyncSaves" | "panel.sync-saves" => !supports_cloud_saves,
        "savesPath" => !supports_cloud_saves || runner != Runner::Legendary,
        "gogSaves" => !supports_cloud_saves || runner != Runner::Gog,
        "iroriLudusaviAutoBackup" | "iroriLudusaviInterval" | "panel.save-backups" => {
            !offers_save_backups
        }
        _ => false,
    }
}

/// Whether a store-specific Launch field is a no-op for `runner` (e.g. Epic's
/// offline ownership bypass on non-Epic games, or store update suppression on
/// sideloaded / external-launcher titles).
pub(super) fn hidden_for_launch_runner(spec: &FieldSpec, runner: Runner) -> bool {
    match spec.path {
        "offlineMode" => runner != Runner::Legendary,
        "ignoreGameUpdates" => !matches!(
            runner,
            Runner::Legendary
                | Runner::Gog
                | Runner::Nile
                | Runner::Zoom
                | Runner::Itch
                | Runner::GameJolt
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::WineKind;

    fn build(kind: WineKind) -> WineInstallation {
        WineInstallation {
            bin: "/opt/runner/bin/wine".into(),
            name: "Test".into(),
            kind,
            ..Default::default()
        }
    }

    #[test]
    fn hidden_for_wine_kind_hides_manual_dxvk_vkd3d_for_proton_and_proton_fields_for_wine() {
        let proton = build(WineKind::Proton);
        let wine = build(WineKind::Wine);
        let unset = WineInstallation::default();

        for path in [
            "autoInstallDxvk",
            "autoInstallVkd3d",
            "iroriDxvkVersion",
            "iroriVkd3dVersion",
            "preferSystemLibs",
        ] {
            let spec = registry::find(path).unwrap();
            assert!(hidden_for_wine_kind(spec, &proton), "{path}");
            assert!(!hidden_for_wine_kind(spec, &wine), "{path}");
            assert!(!hidden_for_wine_kind(spec, &unset), "{path}");
        }

        for path in ["disableUMU", "iroriProtonPreferSdl", "iroriDlssUpgrade"] {
            let spec = registry::find(path).unwrap();
            assert!(!hidden_for_wine_kind(spec, &proton), "{path}");
            assert!(hidden_for_wine_kind(spec, &wine), "{path}");
            assert!(!hidden_for_wine_kind(spec, &unset), "{path}");
        }
    }

    #[test]
    fn hidden_for_parent_off_hides_dlss_indicator_when_upgrade_is_off() {
        let off = serde_json::json!({ "iroriDlssUpgrade": false });
        let on = serde_json::json!({ "iroriDlssUpgrade": true });
        assert!(hidden_for_parent_off("iroriDlssIndicator", &off));
        assert!(!hidden_for_parent_off("iroriDlssIndicator", &on));
    }
}
