use super::*;

#[test]
fn collects_local_modules_and_rejects_external_or_parent_imports() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("tokens.ts"),
        "export const ACCENT: string = '#4FD1C5';\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("pack.ts"),
        r#"
import { definePack } from "./irori-pack.d.ts";
import { ACCENT } from "./tokens.ts";
export default definePack({ id: "studio.demo", seed: { accent: ACCENT } });
"#,
    )
    .unwrap();

    let mods = collect_code_modules(dir.path(), Path::new("pack.ts")).unwrap();
    assert_eq!(mods.len(), 2);
    assert!(mods.contains_key("./pack.ts"));
    assert!(mods.contains_key("./tokens.ts"));

    // External npm package specifier rejected.
    std::fs::write(
        dir.path().join("bad_ext.ts"),
        "import fs from 'node:fs';\nexport default {};\n",
    )
    .unwrap();
    assert!(collect_code_modules(dir.path(), Path::new("bad_ext.ts")).is_err());

    // Parent directory traversal rejected.
    std::fs::write(
        dir.path().join("bad_parent.ts"),
        "import x from '../outside.ts';\nexport default x;\n",
    )
    .unwrap();
    assert!(collect_code_modules(dir.path(), Path::new("bad_parent.ts")).is_err());
}

#[test]
fn classifies_authoring_sources_to_exclude_from_zip() {
    assert!(is_authoring_source_file(Path::new("pack.ts")));
    assert!(is_authoring_source_file(Path::new("components/hud.jsonc")));
    assert!(is_authoring_source_file(Path::new("irori-pack.d.ts")));
    assert!(is_authoring_source_file(Path::new("tsconfig.json")));
    assert!(!is_authoring_source_file(Path::new("manifest.json")));
    assert!(!is_authoring_source_file(Path::new("assets/cover.png")));
}
