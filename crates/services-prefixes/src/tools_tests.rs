use super::*;
use irori_core::{Paths, Runner};
use irori_services::Backend;
use std::sync::OnceLock;

fn init_paths() -> &'static Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let _ = Paths::init(Paths::under(tmp.path()));
        tmp
    });
    dir.path()
}

#[test]
fn prefix_tool_registration_and_visibility_toggle() {
    let root = init_paths();
    let pfx = root.join("prefixes/tools-box");
    std::fs::create_dir_all(pfx.join("drive_c")).unwrap();

    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    crate::register(&backend);

    use crate::PrefixServiceExt as _;
    let tool = GameId::new(Runner::Sideload, "xedit-tool");
    backend.register_prefix_tool(&pfx, &tool, false).unwrap();
    assert!(backend.hidden_tool_game_ids().contains(&tool));

    backend.set_tool_library_visibility(&tool, true).unwrap();
    assert!(!backend.hidden_tool_game_ids().contains(&tool));

    backend.unregister_prefix_tool(&tool).unwrap();
    assert!(!backend.hidden_tool_game_ids().contains(&tool));
}
