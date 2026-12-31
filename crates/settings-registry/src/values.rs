//! Read the values behind conditions on registered fields.
use irori_settings_schema::GamescopeSettings;
use serde_json::Value;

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
