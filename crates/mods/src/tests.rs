#![expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]

use std::collections::{BTreeMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Once;

use irori_core::{Paths, cmd_spec::CancellationToken};
use irori_depot::test_server::{Resp, TestServer};
use irori_settings_schema::AppSettings;
use serde_json::json;

use crate::deploy::{self, LinkKind, deploy_links, deploy_links_using, undeploy};
use crate::fomod::{self, Choices, FileState, GroupKind, PluginType};
use crate::model::new_id;
use crate::thunderstore::{self, GameKeys};
use crate::{Layer, ModEntry, ModLibrary, ModList, ModSource, conflicts, layout, nexus, overlay};

fn init_paths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let root = tempfile::tempdir().expect("tempdir").keep();
        Paths::init(Paths::under(&root));
    });
}

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// Every entry under `dir` (files with their content, folders marked).
fn snapshot(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                out.insert(format!("{rel}/"), String::new());
                walk(root, &path, out);
            } else if meta.file_type().is_symlink() {
                out.insert(rel, "<link>".into());
            } else {
                out.insert(rel, std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn entry(name: &str) -> ModEntry {
    ModEntry {
        id: String::new(),
        name: name.into(),
        version: Some("1.0".into()),
        author: None,
        summary: None,
        source: ModSource::Archive {
            file_name: format!("{name}.zip"),
        },
        addon: false,
        enabled: true,
        installed_at: String::new(),
        size: 0,
        files: 0,
        dependencies: Vec::new(),
        deploy_to_root: false,
        root_strip_prefix: None,
    }
}

/// A game folder, a library and two mods: `a` adds and replaces files,
/// `b` replaces one of `a`'s.
struct Fixture {
    _tmp: tempfile::TempDir,
    game: PathBuf,
    lib: ModLibrary,
    list: ModList,
}

fn fixture() -> Fixture {
    init_paths();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("Game");
    write(&game, "Game.exe", "exe");
    write(&game, "readme.txt", "original readme");
    write(&game, "BepInEx/plugins/keep.dll", "game plugin");
    let lib = ModLibrary::new(tmp.path().join("mods"));
    let mut list = ModList::default();
    let app = AppSettings::default();
    for (name, files) in [
        (
            "Mod A",
            vec![
                ("readme.txt", "a readme"),
                ("BepInEx/plugins/a.dll", "a"),
                ("new/deep/a.cfg", "cfg a"),
            ],
        ),
        (
            "Mod B",
            vec![("readme.txt", "b readme"), ("new/deep/b.cfg", "cfg b")],
        ),
    ] {
        let staging = lib.staging().unwrap();
        let tree = staging.path().join("tree");
        for (rel, body) in files {
            write(&tree, rel, body);
        }
        lib.add(&mut list, &tree, entry(name), None, &app).unwrap();
    }
    Fixture {
        _tmp: tmp,
        game,
        lib,
        list,
    }
}

#[test]
fn ids_are_safe_folder_names() {
    for name in ["Mod A", "../../etc", "", "Ünïcødé ✓", "a.b/c\\d"] {
        let id = new_id(name);
        assert!(crate::is_valid_id(&id), "{id}");
    }
    assert!(new_id("SkyUI 5.2").starts_with("skyui-5-2-"));
    assert!(!crate::is_valid_id("../x"));
    assert!(!crate::is_valid_id("mods.json"));
    assert!(!crate::is_valid_id(".written"));
}

#[test]
fn list_order_moves() {
    let mut list = ModList::default();
    for id in ["a", "b", "c"] {
        list.mods.push(ModEntry {
            id: id.into(),
            ..entry(id)
        });
    }
    assert!(list.move_to("a", 2));
    assert!(!list.move_to("a", 9));
    list.reorder(&["c".into(), "zzz".into()]);
    let ids: Vec<&str> = list.mods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["c", "b", "a"]);
}

#[test]
fn library_adds_replaces_and_removes() {
    let mut f = fixture();
    assert_eq!(f.list.mods.len(), 2);
    let a = f.list.mods[0].clone();
    assert_eq!(a.files, 3);
    assert_eq!(a.size, "a readme".len() as u64 + 1 + 5);
    let mut index = f.lib.index(&a.id).unwrap();
    index.sort();
    assert_eq!(
        index,
        ["BepInEx/plugins/a.dll", "new/deep/a.cfg", "readme.txt"]
    );
    // Reloaded from disk.
    assert_eq!(f.lib.load().unwrap(), f.list);

    // An update keeps its place and switch.
    let app = AppSettings::default();
    f.list.mods[0].enabled = false;
    let staging = f.lib.staging().unwrap();
    write(staging.path(), "t/readme.txt", "a2");
    let new = f
        .lib
        .add(
            &mut f.list,
            &staging.path().join("t"),
            entry("Mod A"),
            Some(&a.id),
            &app,
        )
        .unwrap();
    assert_eq!(f.list.mods[0].id, new);
    assert!(!f.list.mods[0].enabled);
    assert!(!f.lib.root().join(&a.id).exists());

    f.lib.remove(&mut f.list, &new, &app).unwrap();
    assert_eq!(f.list.mods.len(), 1);
    assert!(!f.lib.root().join(&new).exists());
    // Staging folders are gone once dropped.
    drop(staging);
    assert_eq!(
        std::fs::read_dir(f.lib.root().join(".staging"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn hand_edited_ids_cannot_leave_the_library() {
    let f = fixture();
    let mut list = f.list.clone();
    list.mods[0].id = "../../escape".into();
    f.lib.save(&list).unwrap();
    assert_eq!(f.lib.load().unwrap().mods.len(), 1);
    assert!(f.lib.files_dir("../x").is_err());
}

fn round_trip(kinds: &[LinkKind]) {
    let f = fixture();
    let before = snapshot(&f.game);
    let layers = f.lib.layers(&f.list).unwrap();
    let manifest = f.lib.manifest_file();
    let d = deploy_links_using(&f.game, &layers, &manifest, kinds).unwrap();
    assert!(deploy::is_deployed(&manifest));
    let read = |rel: &str| std::fs::read_to_string(f.game.join(rel)).unwrap();
    // Mod B is later in the load order and wins.
    assert_eq!(read("readme.txt"), "b readme");
    assert_eq!(read("BepInEx/plugins/a.dll"), "a");
    assert_eq!(read("BepInEx/plugins/keep.dll"), "game plugin");
    assert_eq!(read("new/deep/a.cfg"), "cfg a");
    assert_eq!(read("readme.txt.irori-original"), "original readme");
    assert_eq!(d.dirs, ["new", "new/deep"]);
    assert!(d.files.iter().all(|f| f.how.is_some()));
    // Deploying twice is refused rather than stacking.
    assert!(deploy_links(&f.game, &layers, &manifest).is_err());

    let report = undeploy(&manifest, &f.lib.written_dir(), &AppSettings::default()).unwrap();
    assert_eq!(report.restored, 1);
    assert_eq!(report.kept, 0);
    assert_eq!(snapshot(&f.game), before);
    assert!(!manifest.exists());
    // Mods are untouched.
    let a = &f.list.mods[0];
    assert_eq!(
        std::fs::read_to_string(f.lib.files_dir(&a.id).unwrap().join("readme.txt")).unwrap(),
        "a readme"
    );
}

#[test]
fn deploy_and_undeploy_restore_the_game_exactly() {
    round_trip(&[LinkKind::Hard]);
    round_trip(&[LinkKind::Copy]);
    #[cfg(unix)]
    round_trip(&[LinkKind::Symbolic]);
}

#[test]
fn files_in_use_leave_the_deployment_untouched() {
    let f = fixture();
    let before = snapshot(&f.game);
    let layers = f.lib.layers(&f.list).unwrap();
    let manifest = f.lib.manifest_file();
    deploy_links(&f.game, &layers, &manifest).unwrap();
    let deployed = snapshot(&f.game);
    let app = AppSettings::default();
    let err = deploy::undeploy_checking(&manifest, &f.lib.written_dir(), &app, |p| {
        p.ends_with("a.dll")
    })
    .unwrap_err();
    assert!(format!("{err:#}").contains("a.dll"), "{err:#}");
    // Nothing moved; the reason is kept for the next attempt.
    assert_eq!(snapshot(&f.game), deployed);
    let record = deploy::read(&manifest).unwrap().unwrap();
    assert!(record.blocked.unwrap().contains("still in use"));
    // Once the file is free, the folder comes back exactly.
    undeploy(&manifest, &f.lib.written_dir(), &app).unwrap();
    assert_eq!(snapshot(&f.game), before);
}

#[test]
fn copies_land_whole_or_not_at_all() {
    let tmp = tempfile::tempdir().unwrap();
    let from = tmp.path().join("from.bin");
    std::fs::write(&from, b"payload").unwrap();
    let to = tmp.path().join("out/to.bin");
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    crate::fsutil::copy_whole(&from, &to).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"payload");
    assert!(!tmp.path().join("out/to.bin.irori-partial").exists());
    // A source that can't be read leaves neither the target nor a partial.
    let missing = tmp.path().join("missing.bin");
    let other = tmp.path().join("out/other.bin");
    assert!(crate::fsutil::copy_whole(&missing, &other).is_err());
    assert!(!other.exists());
    assert!(!tmp.path().join("out/other.bin.irori-partial").exists());
}

#[test]
fn locked_files_are_waited_for_within_a_budget() {
    use crate::fsutil::{is_locked, retry_locked};
    use std::time::Duration;
    let locked = || std::io::Error::from_raw_os_error(if cfg!(windows) { 32 } else { 16 });
    assert!(is_locked(&locked()));
    assert!(!is_locked(&std::io::Error::from(
        std::io::ErrorKind::NotFound
    )));
    let mut tries = 0;
    let result = retry_locked(Duration::from_secs(2), || {
        tries += 1;
        if tries < 3 { Err(locked()) } else { Ok(tries) }
    });
    assert_eq!(result.unwrap(), 3);
    let mut tries = 0;
    let result: std::io::Result<()> = retry_locked(Duration::from_secs(2), || {
        tries += 1;
        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    });
    assert!(result.is_err());
    assert_eq!(tries, 1);
    let mut tries = 0;
    let result: std::io::Result<()> = retry_locked(Duration::ZERO, || {
        tries += 1;
        Err(locked())
    });
    assert!(result.is_err());
    assert_eq!(tries, 1);
}

#[test]
fn undeploy_recovers_from_an_interrupted_deployment() {
    let f = fixture();
    let before = snapshot(&f.game);
    let layers = f.lib.layers(&f.list).unwrap();
    let manifest = f.lib.manifest_file();
    let mut d = deploy_links(&f.game, &layers, &manifest).unwrap();
    // Pretend it stopped before the readme was replaced: the game file is
    // back in place and no step is recorded as done.
    let readme = f.game.join("readme.txt");
    std::fs::remove_file(&readme).unwrap();
    std::fs::rename(f.game.join("readme.txt.irori-original"), &readme).unwrap();
    for file in &mut d.files {
        file.how = None;
    }
    irori_core_io::json_store::write(&manifest, &d).unwrap();
    undeploy(&manifest, &f.lib.written_dir(), &AppSettings::default()).unwrap();
    assert_eq!(snapshot(&f.game), before);

    // Stopped after setting the readme aside, before linking it.
    let mut d = deploy_links(&f.game, &layers, &manifest).unwrap();
    std::fs::remove_file(&readme).unwrap();
    for file in &mut d.files {
        file.how = None;
    }
    irori_core_io::json_store::write(&manifest, &d).unwrap();
    undeploy(&manifest, &f.lib.written_dir(), &AppSettings::default()).unwrap();
    assert_eq!(snapshot(&f.game), before);

    // Running it again is harmless.
    undeploy(&manifest, &f.lib.written_dir(), &AppSettings::default()).unwrap();
    assert_eq!(snapshot(&f.game), before);
}

#[test]
fn files_the_game_writes_are_kept_and_applied_next_time() {
    let mut f = fixture();
    let manifest = f.lib.manifest_file();
    let layers = f.lib.layers(&f.list).unwrap();
    deploy_links_using(&f.game, &layers, &manifest, &[LinkKind::Copy]).unwrap();
    let before_mods = snapshot(f.lib.root());
    // The game changes a mod's file, writes a log in a mod folder, and a
    // save in its own folder.
    write(&f.game, "new/deep/b.cfg", "changed by the game");
    write(&f.game, "new/log.txt", "log");
    write(&f.game, "save.dat", "save");
    let report = undeploy(&manifest, &f.lib.written_dir(), &AppSettings::default()).unwrap();
    assert_eq!(report.kept, 2);
    assert!(!f.game.join("new").exists());
    // The save was the game's own business and stays.
    assert_eq!(
        std::fs::read_to_string(f.game.join("save.dat")).unwrap(),
        "save"
    );
    assert_eq!(f.lib.written_files(), 2);
    // The mods themselves are unchanged.
    let after_mods = snapshot(f.lib.root());
    for (k, v) in &before_mods {
        if !k.starts_with(".written") && k != "deployment.json" {
            assert_eq!(after_mods.get(k), Some(v), "{k}");
        }
    }
    // Next time the game's version wins.
    f.list = f.lib.load().unwrap();
    let layers = f.lib.layers(&f.list).unwrap();
    deploy_links(&f.game, &layers, &manifest).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.game.join("new/deep/b.cfg")).unwrap(),
        "changed by the game"
    );
    assert_eq!(
        std::fs::read_to_string(f.game.join("new/log.txt")).unwrap(),
        "log"
    );
    undeploy(&manifest, &f.lib.written_dir(), &AppSettings::default()).unwrap();
}

#[test]
fn a_replaced_hard_link_is_kept_not_lost() {
    let f = fixture();
    let manifest = f.lib.manifest_file();
    let layers = f.lib.layers(&f.list).unwrap();
    deploy_links_using(&f.game, &layers, &manifest, &[LinkKind::Hard]).unwrap();
    // Games often save by writing a new file and renaming it over the old.
    let cfg = f.game.join("new/deep/a.cfg");
    std::fs::remove_file(&cfg).unwrap();
    std::fs::write(&cfg, "rewritten").unwrap();
    let report = undeploy(&manifest, &f.lib.written_dir(), &AppSettings::default()).unwrap();
    assert_eq!(report.kept, 1);
    assert_eq!(
        std::fs::read_to_string(f.lib.written_dir().join("new/deep/a.cfg")).unwrap(),
        "rewritten"
    );
}

#[test]
fn a_leftover_backup_stops_the_deployment() {
    let f = fixture();
    write(&f.game, "readme.txt.irori-original", "stale");
    let layers = f.lib.layers(&f.list).unwrap();
    let manifest = f.lib.manifest_file();
    assert!(deploy_links(&f.game, &layers, &manifest).is_err());
    assert!(!manifest.exists());
    assert_eq!(
        std::fs::read_to_string(f.game.join("readme.txt")).unwrap(),
        "original readme"
    );
}

#[test]
fn deployment_follows_the_game_folders_letter_case() {
    // Holds on case-sensitive and case-insensitive file systems alike: the
    // spelling comes from the game folder's listing, not from what opens.
    let f = fixture();
    let lib = &f.lib;
    write(&f.game, "Docs/Readme.TXT", "game docs");
    let before = snapshot(&f.game);
    let mut list = ModList::default();
    let staging = lib.staging().unwrap();
    write(staging.path(), "t/bepinex/Plugins/case.dll", "x");
    write(staging.path(), "t/docs/readme.txt", "mod docs");
    lib.add(
        &mut list,
        &staging.path().join("t"),
        entry("Case"),
        None,
        &AppSettings::default(),
    )
    .unwrap();
    let layers = lib.layers(&list).unwrap();
    let plan = deploy::plan(&f.game, &layers).unwrap();
    assert!(plan.contains_key("BepInEx/plugins/case.dll"), "{plan:?}");
    assert!(plan.contains_key("Docs/Readme.TXT"), "{plan:?}");
    assert_eq!(
        crate::align_case(&f.game, "bepinex/PLUGINS/x/y"),
        "BepInEx/plugins/x/y"
    );

    // Putting the replaced file back keeps the game's own spelling.
    let manifest = lib.manifest_file();
    deploy_links(&f.game, &layers, &manifest).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.game.join("Docs/Readme.TXT")).unwrap(),
        "mod docs"
    );
    undeploy(&manifest, &lib.written_dir(), &AppSettings::default()).unwrap();
    assert_eq!(snapshot(&f.game), before);
}

#[test]
fn conflicts_name_the_winner_by_load_order() {
    let a: Vec<String> = vec!["readme.txt".into(), "a.dll".into()];
    let b: Vec<String> = vec!["README.TXT".into(), "b.dll".into()];
    let c: Vec<String> = vec!["b.dll".into()];
    let mods: Vec<(&str, &[String])> = vec![("a", &a), ("b", &b), ("c", &c)];
    let found = conflicts::find(&mods, |p| p.eq_ignore_ascii_case("readme.txt"));
    assert_eq!(found.files.len(), 2);
    let readme = found
        .files
        .iter()
        .find(|f| f.path.eq_ignore_ascii_case("readme.txt"))
        .unwrap();
    assert_eq!(readme.mods, ["a", "b"]);
    assert_eq!(readme.winner(), "b");
    let b = found.of("b").unwrap();
    assert_eq!(b.wins_over.get("a"), Some(&1));
    assert_eq!(b.loses_to.get("c"), Some(&1));
    assert_eq!(b.game_files, 1);
    assert!(!b.hidden);
    assert!(found.of("c").unwrap().wins_over.contains_key("b"));
    // A mod whose every file is overridden does nothing.
    let solo: Vec<String> = vec!["b.dll".into()];
    let mods: Vec<(&str, &[String])> = vec![("x", &solo), ("c", &c)];
    assert!(conflicts::find(&mods, |_| false).of("x").unwrap().hidden);
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in entries {
            if name.ends_with('/') {
                zip.add_directory(*name, opts).unwrap();
            } else {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(body).unwrap();
            }
        }
        zip.finish().unwrap();
    }
    buf.into_inner()
}

#[tokio::test]
async fn zips_unpack_inside_the_destination_only() {
    let tmp = tempfile::tempdir().unwrap();
    let good = tmp.path().join("good.zip");
    std::fs::write(
        &good,
        zip_of(&[
            ("Mod/", b""),
            ("Mod\\Data\\a.esp", b"esp"),
            ("Mod/readme.txt", b"hi"),
        ]),
    )
    .unwrap();
    let out = tmp.path().join("out");
    crate::archive::extract(&good, &out, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(std::fs::read(out.join("Mod/Data/a.esp")).unwrap(), b"esp");

    for evil in ["../escape.txt", "/abs.txt", "Mod/../../escape.txt"] {
        let bad = tmp.path().join("bad.zip");
        std::fs::write(&bad, zip_of(&[("ok.txt", b"ok"), (evil, b"evil")])).unwrap();
        let out = tmp.path().join(format!("bad-out-{}", evil.len()));
        let result = crate::archive::extract(&bad, &out, &CancellationToken::new()).await;
        assert!(result.is_err(), "{evil}");
        assert!(!tmp.path().join("escape.txt").exists());
    }
}

#[test]
fn archives_are_recognised_by_content() {
    let tmp = tempfile::tempdir().unwrap();
    let z = tmp.path().join("mod.bin");
    std::fs::write(&z, zip_of(&[("a", b"a")])).unwrap();
    assert_eq!(crate::archive::kind(&z), Some(crate::archive::Kind::Zip));
    let r = tmp.path().join("mod.dat");
    std::fs::write(&r, b"Rar!\x1a\x07\x01\x00rest").unwrap();
    assert_eq!(crate::archive::kind(&r), Some(crate::archive::Kind::Rar));
    let s = tmp.path().join("x");
    std::fs::write(&s, b"7z\xbc\xaf\x27\x1c\x00\x04").unwrap();
    assert_eq!(
        crate::archive::kind(&s),
        Some(crate::archive::Kind::SevenZip)
    );
    let t = tmp.path().join("notes.txt");
    std::fs::write(&t, b"hello").unwrap();
    assert_eq!(crate::archive::kind(&t), None);
}

#[test]
fn rar_listings_are_read() {
    let seven = "Path = Mod/a.dll\nSize = 3\n\nPath = Mod\\..\\x\nSize = 1\n";
    assert_eq!(
        crate::archive::rar_names_for_test(true, seven),
        ["Mod/a.dll", "Mod\\..\\x"]
    );
    assert_eq!(
        crate::archive::rar_names_for_test(false, "a.txt\nb/c.txt\n\n"),
        ["a.txt", "b/c.txt"]
    );
}

#[test]
fn layout_finds_where_a_mod_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game");
    write(&game, "Data/Skyrim.esm", "");
    write(&game, "SkyrimSE.exe", "");
    let x = tmp.path().join("x");
    write(&x, "Cool Mod v2/Cool Mod/meshes/a.nif", "");
    write(&x, "__MACOSX/._junk", "");
    let root = layout::content_root(&x, &game);
    assert!(root.ends_with("Cool Mod v2/Cool Mod"), "{}", root.display());
    assert_eq!(layout::data_dir(&game).as_deref(), Some("Data"));
    assert_eq!(layout::target_prefix(&root, &game), "Data");

    // A mod already laid out like the game stays at the root.
    let y = tmp.path().join("y");
    write(&y, "wrapper/data/b.esp", "");
    let root = layout::content_root(&y, &game);
    assert!(root.ends_with("wrapper"));
    assert_eq!(layout::target_prefix(&root, &game), "");

    // Games without a data folder take files at their root.
    let plain = tmp.path().join("plain");
    write(&plain, "Game.exe", "");
    assert_eq!(layout::target_prefix(&root, &plain), "");

    let tree = tmp.path().join("tree");
    let n = layout::import(&root, &tree, &game, |rel| Some(layout::prefixed("", rel))).unwrap();
    assert_eq!(n, 1);
    // `data` is spelled as the game spells it.
    assert!(tree.join("Data/b.esp").is_file());
}

const FOMOD_XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<config xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:noNamespaceSchemaLocation="http://qconsulting.ca/fo3/ModConfig5.0.xsd">
  <moduleName> Better Things </moduleName>
  <moduleImage path="fomod\images\cover.png"/>
  <requiredInstallFiles>
    <folder source="Core" destination=""/>
  </requiredInstallFiles>
  <installSteps order="Explicit">
    <installStep name="Textures">
      <optionalFileGroups order="Explicit">
        <group name="Resolution" type="SelectExactlyOne">
          <plugins order="Explicit">
            <plugin name="2K">
              <description>Sharper.</description>
              <image path="fomod\images\2k.png"/>
              <files><folder source="Textures\2K" destination="textures" priority="0"/></files>
              <conditionFlags><flag name="res">2k</flag></conditionFlags>
              <typeDescriptor><type name="Recommended"/></typeDescriptor>
            </plugin>
            <plugin name="1K">
              <description>Faster.</description>
              <files><folder source="textures\1k" destination="textures"/></files>
              <conditionFlags><flag name="res">1k</flag></conditionFlags>
              <typeDescriptor><type name="Optional"/></typeDescriptor>
            </plugin>
          </plugins>
        </group>
        <group name="Extras" type="SelectAny">
          <plugins order="Ascending">
            <plugin name="Zeta patch">
              <description/>
              <files><file source="Patches\zeta.esp" destination="zeta.esp"/></files>
              <typeDescriptor>
                <dependencyType>
                  <defaultType name="NotUsable"/>
                  <patterns>
                    <pattern>
                      <dependencies operator="And"><fileDependency file="Zeta.esm" state="Active"/></dependencies>
                      <type name="Recommended"/>
                    </pattern>
                  </patterns>
                </dependencyType>
              </typeDescriptor>
            </plugin>
            <plugin name="Alpha patch">
              <description>Always useful.</description>
              <files><file source="Patches\alpha.esp" destination="patches\" alwaysInstall="false"/></files>
              <typeDescriptor><type name="Optional"/></typeDescriptor>
            </plugin>
          </plugins>
        </group>
      </optionalFileGroups>
    </installStep>
    <installStep name="Only for 2K">
      <visible><flagDependency flag="res" value="2k"/></visible>
      <optionalFileGroups>
        <group name="Normals" type="SelectAll">
          <plugins>
            <plugin name="Normal maps">
              <description>Required with 2K.</description>
              <files><file source="Textures\2K_n.dds" destination="textures\n.dds"/></files>
              <typeDescriptor><type name="Required"/></typeDescriptor>
            </plugin>
          </plugins>
        </group>
      </optionalFileGroups>
    </installStep>
  </installSteps>
  <conditionalFileInstalls>
    <patterns>
      <pattern>
        <dependencies operator="Or">
          <flagDependency flag="res" value="1k"/>
          <flagDependency flag="never" value="on"/>
        </dependencies>
        <files><file source="Extra\low.ini" destination="low.ini" priority="5"/></files>
      </pattern>
    </patterns>
  </conditionalFileInstalls>
</config>"#;

fn utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

#[test]
fn fomod_parses_steps_groups_and_conditions() {
    let config = fomod::parse(&utf16le_with_bom(FOMOD_XML)).unwrap();
    assert_eq!(config.name, "Better Things");
    assert_eq!(config.image.as_deref(), Some("fomod\\images\\cover.png"));
    assert_eq!(config.required.len(), 1);
    assert_eq!(config.steps.len(), 2);
    let group = &config.steps[0].groups[0];
    assert_eq!(group.kind, GroupKind::ExactlyOne);
    assert_eq!(group.plugins[0].name, "2K");
    assert_eq!(
        group.plugins[0].image.as_deref(),
        Some("fomod\\images\\2k.png")
    );
    // Ascending order sorts by name.
    assert_eq!(config.steps[0].groups[1].plugins[0].name, "Alpha patch");
    assert_eq!(
        config.steps[0].groups[1].plugins[0].files[0].destination,
        "patches/alpha.esp"
    );

    let no_files = |_: &str| FileState::Missing;
    let zeta = |p: &str| {
        if p.eq_ignore_ascii_case("zeta.esm") {
            FileState::Active
        } else {
            FileState::Missing
        }
    };
    let patch = &config.steps[0].groups[1].plugins[1];
    let flags = Default::default();
    assert_eq!(
        fomod::ModuleConfig::plugin_type(patch, &flags, &no_files),
        PluginType::NotUsable
    );
    assert_eq!(
        fomod::ModuleConfig::plugin_type(patch, &flags, &zeta),
        PluginType::Recommended
    );

    // Defaults: the recommended 2K, then the 2K-only step with its
    // required option.
    let choices = config.default_choices(&no_files);
    assert_eq!(choices.0[0], vec![vec![true, false], vec![false, false]]);
    assert!(config.step_visible(1, &choices, &no_files));
    assert_eq!(choices.0[1], vec![vec![true]]);
    assert!(config.group_valid(0, 0, &choices));
    let files = config.files(&choices, &no_files);
    let sources: Vec<&str> = files.iter().map(|f| f.source.as_str()).collect();
    assert_eq!(sources, ["Core", "Textures/2K", "Textures/2K_n.dds"]);

    // Picking 1K hides the 2K step and adds the conditional file last.
    let mut one_k = choices.clone();
    one_k.0[0][0] = vec![false, true];
    assert!(!config.step_visible(1, &one_k, &no_files));
    let files = config.files(&one_k, &no_files);
    let sources: Vec<&str> = files.iter().map(|f| f.source.as_str()).collect();
    assert_eq!(sources, ["Core", "textures/1k", "Extra/low.ini"]);

    let none = Choices(vec![vec![vec![false, false], vec![]]]);
    assert!(!config.group_valid(0, 0, &none));
}

#[test]
fn fomod_installs_chosen_files_case_insensitively() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("pkg");
    write(&root, "fomod/ModuleConfig.xml", FOMOD_XML);
    write(&root, "core/base.esp", "base");
    write(&root, "textures/2k/rock.dds", "2k rock");
    write(&root, "textures/1k/rock.dds", "1k rock");
    write(&root, "Textures/2K_n.dds", "normals");
    write(&root, "extra/low.ini", "low");
    let (found_root, xml) = fomod::find(tmp.path()).unwrap();
    assert_eq!(found_root, root);
    let config = fomod::parse(&std::fs::read(xml).unwrap()).unwrap();
    let no_files = |_: &str| FileState::Missing;
    let choices = config.default_choices(&no_files);
    let tree = tmp.path().join("tree");
    let n = fomod::install(&root, &config.files(&choices, &no_files), &tree).unwrap();
    assert_eq!(n, 3);
    assert_eq!(
        std::fs::read_to_string(tree.join("base.esp")).unwrap(),
        "base"
    );
    assert_eq!(
        std::fs::read_to_string(tree.join("textures/rock.dds")).unwrap(),
        "2k rock"
    );
    assert_eq!(
        std::fs::read_to_string(tree.join("textures/n.dds")).unwrap(),
        "normals"
    );
}

#[test]
fn fomod_refuses_unsafe_paths_and_bad_xml() {
    let evil = r#"<config><moduleName>x</moduleName><requiredInstallFiles>
        <file source="a.esp" destination="..\..\evil.esp"/></requiredInstallFiles></config>"#;
    assert!(fomod::parse(evil.as_bytes()).is_err());
    // A leading separator stays inside the installer's folder.
    let rooted = r#"<config><requiredInstallFiles><file source="\etc\passwd"/></requiredInstallFiles></config>"#;
    assert_eq!(
        fomod::parse(rooted.as_bytes()).unwrap().required[0].source,
        "etc/passwd"
    );
    assert!(fomod::parse(b"<config><unclosed></config>").is_err());
    assert!(fomod::parse(b"<notaconfig/>").is_err());
    // Entities from a DTD are not expanded.
    let dtd =
        r#"<!DOCTYPE config [<!ENTITY x "boom">]><config><moduleName>&x;</moduleName></config>"#;
    assert!(fomod::parse(dtd.as_bytes()).is_err());
}

fn ecosystem_json() -> serde_json::Value {
    json!({
        "games": {
            "lethal-company": {
                "r2modman": [{
                    "meta": { "displayName": "Lethal Company" },
                    "distributions": [{ "platform": "steam", "identifier": "1966720" }],
                    "exeNames": ["Lethal Company.exe"],
                    "additionalSearchStrings": ["lc"],
                    "packageLoader": "bepinex",
                    "installRules": [
                        { "route": "BepInEx/plugins", "defaultFileExtensions": [".dll"], "trackingMethod": "subdir", "isDefaultLocation": true },
                        { "route": "BepInEx/monomod", "defaultFileExtensions": [".mm.dll"], "trackingMethod": "subdir", "isDefaultLocation": false },
                        { "route": "BepInEx/config", "defaultFileExtensions": [], "trackingMethod": "none", "isDefaultLocation": false }
                    ]
                }]
            },
            "riskofrain2": {
                "r2modman": [{
                    "meta": { "displayName": "Risk of Rain 2" },
                    "distributions": [{ "platform": "epic-games-store", "identifier": "4b3dcc5723454a47a9112d8fe8fd5f5c" }],
                    "exeNames": ["Risk of Rain 2.exe"],
                    "packageLoader": "bepinex",
                    "installRules": [{ "route": "BepInEx/plugins", "defaultFileExtensions": [".dll"], "trackingMethod": "subdir", "isDefaultLocation": true }]
                }]
            },
            "northstar-game": {
                "r2modman": [{ "meta": { "displayName": "Titanfall 2" }, "packageLoader": "northstar", "installRules": [] }]
            },
            "no-r2": { "meta": {} }
        },
        "modloaderPackages": [
            { "packageId": "BepInEx-BepInExPack", "rootFolder": "BepInExPack", "loader": "bepinex" }
        ]
    })
}

#[test]
fn thunderstore_ecosystem_finds_games() {
    let eco = thunderstore::parse_ecosystem(&ecosystem_json());
    assert_eq!(eco.communities.len(), 3);
    let lc = eco.community("lethal-company").unwrap();
    assert!(lc.supported());
    assert!(!eco.community("northstar-game").unwrap().supported());
    let by_steam = GameKeys {
        steam_id: Some("1966720"),
        title: "something else",
        ..Default::default()
    };
    assert_eq!(eco.find(&by_steam).unwrap().id, "lethal-company");
    let by_epic = GameKeys {
        epic_ids: vec!["4B3DCC5723454A47A9112D8FE8FD5F5C"],
        title: "x",
        ..Default::default()
    };
    assert_eq!(eco.find(&by_epic).unwrap().id, "riskofrain2");
    let by_title = GameKeys {
        title: "Risk of Rain™ 2",
        ..Default::default()
    };
    assert_eq!(eco.find(&by_title).unwrap().id, "riskofrain2");
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "lethal company.EXE", "");
    let by_exe = GameKeys {
        title: "My copy",
        game_dir: Some(tmp.path()),
        ..Default::default()
    };
    assert_eq!(eco.find(&by_exe).unwrap().id, "lethal-company");
    assert!(
        eco.find(&GameKeys {
            title: "Hades",
            ..Default::default()
        })
        .is_none()
    );
}

#[test]
fn thunderstore_packages_follow_install_rules() {
    let eco = thunderstore::parse_ecosystem(&ecosystem_json());
    let lc = eco.community("lethal-company").unwrap();
    let r = |rel: &str| thunderstore::route(lc, None, "Team-Mod", rel);
    assert_eq!(
        r("Mod.dll").as_deref(),
        Some("BepInEx/plugins/Team-Mod/Mod.dll")
    );
    assert_eq!(
        r("Hook.mm.dll").as_deref(),
        Some("BepInEx/monomod/Team-Mod/Hook.mm.dll")
    );
    assert_eq!(
        r("plugins/sub/a.dll").as_deref(),
        Some("BepInEx/plugins/Team-Mod/sub/a.dll")
    );
    assert_eq!(
        r("BepInEx/config/x.cfg").as_deref(),
        Some("BepInEx/config/x.cfg")
    );
    assert_eq!(
        r("assets/x.bundle").as_deref(),
        Some("BepInEx/plugins/Team-Mod/assets/x.bundle")
    );
    assert_eq!(r("manifest.json"), None);
    assert_eq!(r("README.md"), None);
    let loader = eco.loader_package(lc, "bepinex-bepinexpack").unwrap();
    let l = |rel: &str| thunderstore::route(lc, Some(loader), "BepInEx-BepInExPack", rel);
    assert_eq!(l("BepInExPack/winhttp.dll").as_deref(), Some("winhttp.dll"));
    assert_eq!(
        l("BepInExPack/BepInEx/core/BepInEx.dll").as_deref(),
        Some("BepInEx/core/BepInEx.dll")
    );
    assert_eq!(l("icon.png"), None);
}

#[test]
fn thunderstore_answers_are_parsed() {
    assert_eq!(
        thunderstore::split_dependency("BepInEx-BepInExPack-5.4.2100"),
        Some(("BepInEx".into(), "BepInExPack".into()))
    );
    assert_eq!(
        thunderstore::split_dependency("Team-Mod_With-Dash-1.0.0"),
        Some(("Team".into(), "Mod_With-Dash".into()))
    );
    assert_eq!(thunderstore::split_dependency("nonsense"), None);
    let page = thunderstore::parse_search(&json!({
        "count": 2, "next": "https://thunderstore.io/…page=2",
        "results": [
            { "namespace": "a", "name": "More_Company", "download_count": 5, "description": "d" },
            { "namespace": "b", "name": "Nsfw", "is_nsfw": true }
        ]
    }));
    assert_eq!(page.total, 2);
    assert!(page.has_more);
    assert_eq!(page.results.len(), 1);
    assert_eq!(page.results[0].display_name(), "More Company");
    let foreign = json!({ "namespace": "a", "name": "b", "latest": { "download_url": "https://evil.example/x.zip" } });
    assert!(thunderstore::parse_package(&foreign).is_none());
    let listed = json!({
        "namespace": "a", "name": "b",
        "latest": { "download_url": "https://thunderstore.io/package/download/a/b/1.0.0/" },
        "community_listings": [{ "community": "riskofrain2" }, { "community": "valheim" }]
    });
    assert_eq!(
        thunderstore::parse_package(&listed).unwrap().communities,
        ["riskofrain2", "valheim"]
    );
}

#[test]
fn thunderstore_search_tolerates_object_string_and_null_categories() {
    let page = thunderstore::parse_search(&json!({
        "count": 3,
        "results": [
            {
                "namespace": "a",
                "name": "ObjCats",
                "categories": [{"name": "Gameplay"}, {"name": "UI"}]
            },
            {
                "namespace": "b",
                "name": "StrCats",
                "categories": ["Audio"]
            },
            {
                "namespace": "c",
                "name": "NullCats",
                "categories": null
            }
        ]
    }));
    assert_eq!(page.results.len(), 3);
    assert_eq!(page.results[0].categories, vec!["Gameplay", "UI"]);
    assert_eq!(page.results[1].categories, vec!["Audio"]);
    assert!(page.results[2].categories.is_empty());
}

#[test]
fn thunderstore_url_and_segment_validation_rejects_untrusted_inputs() {
    assert!(thunderstore::is_trusted_download_url(
        "https://thunderstore.io/package/download/a/b/1.0.0/"
    ));
    assert!(thunderstore::is_trusted_download_url(
        "https://gcdn.thunderstore.io/live/repository/packages/a-b-1.0.0.zip"
    ));
    assert!(!thunderstore::is_trusted_download_url(
        "http://thunderstore.io/package/download/a/b/1.0.0/"
    ));
    assert!(!thunderstore::is_trusted_download_url(
        "https://evil.example/thunderstore.io/x.zip"
    ));
    assert!(!thunderstore::is_trusted_download_url(
        "https://notthunderstore.io/x.zip"
    ));

    for bad in ["", ".", "..", "a/b", "a\\b", "a?x=1", "a#frag", "a%2fb"] {
        assert!(
            thunderstore::validate_segment(bad, "seg").is_err(),
            "segment should fail: {bad}"
        );
        assert!(
            thunderstore::validate_version(bad).is_err(),
            "version should fail: {bad}"
        );
    }
    assert!(thunderstore::validate_segment("BepInEx_Pack-2", "seg").is_ok());
    assert!(thunderstore::validate_version("1.2.3-beta.1").is_ok());
}

#[tokio::test]
async fn thunderstore_resolve_with_version_uses_pinned_version_dependencies() {
    let server = TestServer::start(|req| match req.path.as_str() {
        "/api/experimental/package/T/App/1.0.0/" => Resp::json(json!({
            "namespace": "T",
            "name": "App",
            "version_number": "1.0.0",
            "dependencies": ["L-OldDep-1.0.0"],
            "download_url": "https://thunderstore.io/package/download/T/App/1.0.0/"
        })),
        "/api/experimental/package/T/App/" => Resp::json(json!({
            "namespace": "T",
            "name": "App",
            "latest": {
                "version_number": "2.0.0",
                "dependencies": ["L-NewDep-2.0.0"],
                "download_url": "https://thunderstore.io/package/download/T/App/2.0.0/"
            }
        })),
        "/api/experimental/package/L/OldDep/" => Resp::json(json!({
            "namespace": "L",
            "name": "OldDep",
            "latest": {
                "version_number": "1.0.0",
                "dependencies": [],
                "download_url": "https://thunderstore.io/package/download/L/OldDep/1.0.0/"
            }
        })),
        _ => Resp::status(404),
    });
    let order = thunderstore::resolve_with_version(
        &server.base(),
        "T",
        "App",
        Some("1.0.0"),
        &HashSet::new(),
    )
    .await
    .unwrap();
    let names: Vec<String> = order.iter().map(|p| p.full_name()).collect();
    assert_eq!(names, ["L-OldDep", "T-App"]);
    assert_eq!(order[1].version, "1.0.0");
}

#[tokio::test]
async fn net_read_json_bounded_rejects_oversized_responses() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let server = TestServer::start(|req| match req.path.as_str() {
        "/ok" => Resp::json(json!({"ok": true})),
        "/big" => Resp::json(json!({"pad": "a".repeat(512)})),
        _ => Resp::status(404),
    });
    let client = reqwest::Client::new();
    let ok_resp = client
        .get(format!("{}/ok", server.base()))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = crate::net::read_json_bounded(ok_resp, 128, "test")
        .await
        .unwrap();
    assert_eq!(v["ok"], true);

    // Oversized Content-Length rejected before reading body.
    let big_resp = client
        .get(format!("{}/big", server.base()))
        .send()
        .await
        .unwrap();
    let err = crate::net::read_json_bounded::<serde_json::Value>(big_resp, 128, "test")
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("size limit"));

    // Oversized chunked response (no Content-Length) rejected while streaming.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let chunked_task = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut req_buf = [0u8; 512];
            let _ = stream.read(&mut req_buf).await;
            let body = format!(r#"{{"pad":"{}"}}"#, "b".repeat(512));
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    let chunked_resp = client
        .get(format!("http://{addr}/chunked"))
        .send()
        .await
        .unwrap();
    assert_eq!(chunked_resp.content_length(), None);
    let err = crate::net::read_json_bounded::<serde_json::Value>(chunked_resp, 128, "test")
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("size limit"));
    let _ = chunked_task.await;
}

#[test]
fn mod_manager_links_are_parsed() {
    use thunderstore::ModManagerLink;
    let link =
        ModManagerLink::parse("ror2mm://v1/install/thunderstore.io/bbepis/BepInExPack/5.4.2100/")
            .unwrap();
    assert_eq!(link.full_name(), "bbepis-BepInExPack");
    assert_eq!(link.version, "5.4.2100");
    assert!(
        ModManagerLink::parse("ror2mm://v1/install/valheim.thunderstore.io/a/b_c/1.0.0").is_some()
    );
    for bad in [
        "ror2mm://v1/install/evil.example/a/b/1.0.0/",
        "ror2mm://v1/install/thunderstore.io/a/../1.0.0/",
        "ror2mm://v1/install/thunderstore.io/a/b%2F..%2Fc/1.0.0/",
        "ror2mm://v2/install/thunderstore.io/a/b/1.0.0/",
        "ror2mm://v1/install/thunderstore.io/a/b/",
        "nxm://a/mods/1/files/2",
    ] {
        assert_eq!(ModManagerLink::parse(bad), None, "{bad}");
    }
}

#[tokio::test]
async fn thunderstore_resolves_dependencies_first() {
    let server = TestServer::start(|req| {
        let pkg = |ns: &str, name: &str, deps: &[&str]| {
            Resp::json(json!({
                "namespace": ns, "name": name,
                "latest": {
                    "version_number": "1.0.0",
                    "dependencies": deps,
                    "download_url": format!("https://thunderstore.io/package/download/{ns}/{name}/1.0.0/"),
                }
            }))
        };
        match req.path.as_str() {
            "/api/experimental/package/T/Top/" => {
                pkg("T", "Top", &["L-Lib-1.0.0", "BepInEx-BepInExPack-5.4.0"])
            }
            "/api/experimental/package/L/Lib/" => {
                pkg("L", "Lib", &["BepInEx-BepInExPack-5.4.0", "T-Top-1.0.0"])
            }
            "/api/experimental/package/BepInEx/BepInExPack/" => pkg("BepInEx", "BepInExPack", &[]),
            _ => Resp::status(404),
        }
    });
    let base = server.base();
    let order = thunderstore::resolve(&base, "T", "Top", &HashSet::new())
        .await
        .unwrap();
    let names: Vec<String> = order.iter().map(|p| p.full_name()).collect();
    assert_eq!(names, ["BepInEx-BepInExPack", "L-Lib", "T-Top"]);
    let installed: HashSet<String> = ["bepinex-bepinexpack".to_string()].into();
    let order = thunderstore::resolve(&base, "T", "Top", &installed)
        .await
        .unwrap();
    assert_eq!(order.len(), 2);
    assert!(
        thunderstore::resolve(&base, "No", "Such", &HashSet::new())
            .await
            .is_err()
    );
}

#[test]
fn nexus_links_parse_and_hide_their_key() {
    let link = nexus::NxmLink::parse(
        "nxm://SkyrimSpecialEdition/mods/266/files/1234?key=SECRETKEY&expires=1700000000&user_id=1",
    )
    .unwrap();
    assert_eq!(link.domain, "skyrimspecialedition");
    assert_eq!((link.mod_id, link.file_id), (266, 1234));
    assert_eq!(link.expires, Some(1_700_000_000));
    assert!(!format!("{link:?}").contains("SECRETKEY"));
    assert!(!format!("{:?}", nexus::ApiKey("SECRET".into())).contains("SECRET"));
    assert!(nexus::NxmLink::parse("https://x/mods/1/files/2").is_none());
    assert!(nexus::NxmLink::parse("nxm://game/mods/x/files/2").is_none());
    assert!(nexus::NxmLink::parse("nxm://ga_me/mods/1/files/2").is_none());
    assert_eq!(
        nexus::parse_mod_url("https://www.nexusmods.com/stardewvalley/mods/2400?tab=files"),
        Some(("stardewvalley".into(), 2400))
    );
    assert_eq!(
        nexus::parse_mod_url("https://evil.com/stardewvalley/mods/1"),
        None
    );
}

#[tokio::test]
async fn nexus_search_asks_graphql_with_the_text_as_a_variable() {
    let server = TestServer::start(|req| {
        if req.method != "POST" || req.path != "/v2/graphql" || req.header("apikey") != Some("k3y")
        {
            return Resp::status(404);
        }
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let vars = &body["variables"];
        assert_eq!(vars["filter"]["gameDomainName"][0]["value"], "skyrim");
        assert_eq!(vars["filter"]["filter"][0]["op"], "OR");
        assert_eq!(vars["filter"]["filter"][0]["name"][0]["value"], "sky ui");
        assert_eq!(vars["filter"]["filter"][0]["name"][0]["op"], "WILDCARD");
        assert_eq!(
            vars["filter"]["filter"][0]["description"][0]["value"],
            "sky ui"
        );
        assert!(!body["query"].as_str().unwrap().contains("sky ui"));
        Resp::json(json!({ "data": { "mods": { "totalCount": 2, "nodes": [
            { "modId": 3863, "name": "SkyUI", "summary": "s", "author": "a", "version": "5.2",
              "downloads": 10, "endorsements": "7", "thumbnailUrl": "https://img/x.png", "adultContent": false },
            { "modId": 9, "name": "Adult", "adultContent": true },
            { "name": "No id" }
        ] } } }))
    });
    let client = nexus::Client::with_base(&server.base(), nexus::ApiKey("k3y".into()));
    let page = client.search("skyrim", " sky* ui? ", 0).await.unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.mods.len(), 1);
    assert_eq!(page.mods[0].mod_id, 3863);
    assert_eq!(page.mods[0].endorsements, 7);
    assert_eq!(page.mods[0].thumbnail.as_deref(), Some("https://img/x.png"));
    assert!(client.search("../x", "a", 0).await.is_err());
    let empty = nexus::search_request("skyrim", "  ", 20);
    assert!(empty["variables"]["filter"].get("nameStemmed").is_none());
    assert_eq!(empty["variables"]["offset"], 20);
    let failed = nexus::parse_search(&json!({ "errors": [{ "message": "bad" }] }));
    assert!(format!("{:#}", failed.unwrap_err()).contains("bad"));
}

#[tokio::test]
async fn nexus_client_sends_the_key_and_explains_refusals() {
    let server = TestServer::start(|req| {
        if req.header("apikey") != Some("k3y") {
            return Resp::status(401);
        }
        match req.path.as_str() {
            "/v1/users/validate.json" => Resp::json(json!({ "name": "Ana", "is_premium": false })),
            "/v1/games/g/mods/1/files.json" => Resp::json(json!({ "files": [
                { "file_id": 1, "name": "Old", "category_name": "OLD_VERSION", "uploaded_timestamp": 9 },
                { "file_id": 2, "name": "Main", "category_name": "MAIN", "size_in_bytes": 10, "uploaded_timestamp": 5 },
                { "file_id": 3, "name": "Newer", "category_name": "OPTIONAL", "uploaded_timestamp": 7 }
            ]})),
            p if p.starts_with("/v1/games/g/mods/1/files/2/download_link.json?key=abc") => {
                Resp::json(json!([{ "URI": "https://cdn.example/f.zip" }]))
            }
            p if p.starts_with("/v1/games/g/mods/1/files/2/download_link.json") => {
                Resp::status(403)
            }
            _ => Resp::status(404),
        }
    });
    let client = nexus::Client::with_base(&server.base(), nexus::ApiKey("k3y".into()));
    let user = client.validate().await.unwrap();
    assert_eq!(user.name, "Ana");
    assert!(!user.is_premium);
    let files = client.files("g", 1).await.unwrap();
    let ids: Vec<u64> = files.iter().map(|f| f.file_id).collect();
    assert_eq!(ids, [3, 2, 1]);
    let mut link = nexus::NxmLink::parse("nxm://g/mods/1/files/2").unwrap();
    let err = client.download_url(&link).await.unwrap_err();
    assert!(format!("{err:#}").contains("Premium"));
    link.key = Some("abc".into());
    link.expires = Some(1);
    assert_eq!(
        client.download_url(&link).await.unwrap(),
        "https://cdn.example/f.zip"
    );
    let bad = nexus::Client::with_base(&server.base(), nexus::ApiKey("nope".into()));
    assert!(format!("{:#}", bad.validate().await.unwrap_err()).contains("API key"));
}

#[test]
fn overlay_options_and_mount_table() {
    let layers = vec![
        Layer {
            id: "a".into(),
            dir: "/m/a/files".into(),
            excluded: Default::default(),
        },
        Layer {
            id: "b".into(),
            dir: "/m/b/files".into(),
            excluded: Default::default(),
        },
    ];
    assert_eq!(
        overlay::mount_options(
            Path::new("/g"),
            &layers,
            Path::new("/m/.written"),
            Path::new("/m/.work")
        ),
        "lowerdir=/m/b/files:/m/a/files:/g,upperdir=/m/.written,workdir=/m/.work"
    );
    assert!(!overlay::paths_supported(&[Path::new("/games/a:b")]));
    assert!(overlay::paths_supported(&[Path::new("/games/My Game")]));
    let info = "36 35 0:31 / /games/My\\040Game rw,nosuid - fuse.fuse-overlayfs fuse-overlayfs rw\n\
                37 35 0:32 / /other rw - ext4 /dev/sda1 rw\n";
    assert!(overlay::mounted_in(info, Path::new("/games/My Game")));
    assert!(!overlay::mounted_in(info, Path::new("/other")));
}

#[test]
fn overlay_settles_game_writes_into_the_game_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game");
    write(&game, "saves/old.sav", "old");
    write(&game, "settings.ini", "default");
    let upper = tmp.path().join("upper");
    write(&upper, "saves/new.sav", "new");
    write(&upper, "settings.ini", "changed");
    write(&upper, "BepInEx/config/mod.cfg", "mod config");
    write(&upper, "BepInEx/LogOutput.log", "log");
    write(&upper, "saves/.wh.old.sav", "");
    let mod_files: HashSet<String> = ["bepinex/plugins/m/m.dll".to_string()].into();
    let moved = overlay::settle(&game, &upper, &mod_files).unwrap();
    assert_eq!(moved, 2);
    assert_eq!(
        std::fs::read_to_string(game.join("saves/new.sav")).unwrap(),
        "new"
    );
    assert_eq!(
        std::fs::read_to_string(game.join("settings.ini")).unwrap(),
        "changed"
    );
    // Writes inside the mods' own folders stay with the mods.
    assert!(upper.join("BepInEx/config/mod.cfg").exists());
    assert!(upper.join("BepInEx/LogOutput.log").exists());
    // The game deleting its file does not hide it next time.
    assert!(!upper.join("saves/.wh.old.sav").exists());
    assert!(game.join("saves/old.sav").exists());
}

#[test]
fn overlay_mount_probe_cache_latches_and_caches() {
    use std::cell::Cell;

    let cache = overlay::MountProbeCache::new();
    let calls = Cell::new(0);
    assert!(cache.get_or_probe(|| {
        calls.set(calls.get() + 1);
        true
    }));
    // Cached result does not re-run the probe.
    assert!(cache.get_or_probe(|| {
        calls.set(calls.get() + 1);
        false
    }));
    assert_eq!(calls.get(), 1);

    // Runtime failure latches Unavailable even after an earlier Available probe.
    cache.mark_unavailable();
    assert!(!cache.get_or_probe(|| {
        calls.set(calls.get() + 1);
        true
    }));
    assert_eq!(calls.get(), 1);

    // An initial failure caches Unavailable without re-probing.
    let failed = overlay::MountProbeCache::new();
    let fail_calls = Cell::new(0);
    assert!(!failed.get_or_probe(|| {
        fail_calls.set(fail_calls.get() + 1);
        false
    }));
    assert!(!failed.get_or_probe(|| {
        fail_calls.set(fail_calls.get() + 1);
        true
    }));
    assert_eq!(fail_calls.get(), 1);

    // Marking unavailable before any probe avoids probing altogether.
    let pre_marked = overlay::MountProbeCache::new();
    pre_marked.mark_unavailable();
    assert!(!pre_marked.get_or_probe(|| panic!("probe must not run after mark_unavailable")));
}

#[test]
fn overlay_environment_mount_errors_are_classified() {
    for env_err in [
        "fuse-overlayfs failed: fusermount3: mount failed: Operation not permitted",
        "fuse-overlayfs failed: fuse-overlayfs: cannot mount: Operation not permitted",
        "fuse-overlayfs failed: fuse: failed to open /dev/fuse: Permission denied",
        "fuse-overlayfs failed: fuse: device not found, try 'modprobe fuse' first",
    ] {
        assert!(overlay::is_environment_mount_error(env_err), "{env_err}");
    }
    for other_err in [
        "mods are already mounted over /games/Skyrim",
        "a folder name holds a character fuse-overlayfs can't take",
        "fuse-overlayfs failed: No such file or directory",
        "fuse-overlayfs failed: Device or resource busy",
    ] {
        assert!(
            !overlay::is_environment_mount_error(other_err),
            "{other_err}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn overlay_probe_cleans_up_temp_dirs_on_success_and_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let mount_tool = Path::new("/fake/fuse-overlayfs");
    let unmount_tool = Path::new("/fake/fusermount3");

    // Failed mount returns false, skips unmount, and leaves no temp dirs behind.
    let mut calls: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let ok = overlay::probe_mount_in(
        mount_tool,
        unmount_tool,
        tmp.path(),
        |prog, args| {
            calls.push((
                prog.to_path_buf(),
                args.iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect(),
            ));
            false
        },
        |_| false,
    );
    assert!(!ok);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, mount_tool);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);

    // Successful mount verifies mount state, unmounts cleanly, and removes temp dirs.
    let mut calls: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let mounted = std::cell::Cell::new(false);
    let ok = overlay::probe_mount_in(
        mount_tool,
        unmount_tool,
        tmp.path(),
        |prog, args| {
            let argv: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if prog == mount_tool {
                assert_eq!(argv.len(), 3);
                assert_eq!(argv[0], "-o");
                assert!(argv[1].contains("lowerdir="));
                assert!(argv[1].contains(",upperdir="));
                assert!(argv[1].contains(",workdir="));
                mounted.set(true);
            } else if prog == unmount_tool {
                assert_eq!(argv[0], "-u");
                mounted.set(false);
            }
            calls.push((prog.to_path_buf(), argv));
            true
        },
        |_| mounted.get(),
    );
    assert!(ok);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, mount_tool);
    assert_eq!(calls[1].0, unmount_tool);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);

    // If `-u` leaves the probe mounted, falls back to `-uz` and cleans up.
    let mut calls: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let mounted = std::cell::Cell::new(false);
    let ok = overlay::probe_mount_in(
        mount_tool,
        unmount_tool,
        tmp.path(),
        |prog, args| {
            let argv: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if prog == mount_tool {
                mounted.set(true);
            } else if prog == unmount_tool && argv[0] == "-uz" {
                mounted.set(false);
            }
            calls.push((prog.to_path_buf(), argv));
            true
        },
        |_| mounted.get(),
    );
    assert!(ok);
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[1].1[0], "-u");
    assert_eq!(calls[2].1[0], "-uz");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);

    // Nonexistent binary returns false and leaves no temp dirs behind.
    let ok = overlay::probe_mount_in(
        Path::new("/nonexistent/irori-missing-fuse-overlayfs"),
        unmount_tool,
        tmp.path(),
        |prog, args| {
            std::process::Command::new(prog)
                .args(args)
                .output()
                .is_ok_and(|o| o.status.success())
        },
        |_| false,
    );
    assert!(!ok);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

/// Mounts a real overlay; needs `fuse-overlayfs` and `/dev/fuse`.
#[tokio::test]
#[ignore]
async fn overlay_mounts_over_the_game_folder() {
    let Some(tool) = overlay::tool() else {
        panic!("fuse-overlayfs is not installed");
    };
    let f = fixture();
    let before = snapshot(&f.game);
    let layers = f.lib.layers(&f.list).unwrap();
    let lower: Vec<Layer> = layers[..layers.len() - 1].to_vec();
    overlay::mount(
        &tool,
        &f.game,
        &lower,
        &f.lib.written_dir(),
        &f.lib.work_dir(),
    )
    .await
    .unwrap();
    assert!(overlay::is_mounted(&f.game));
    assert_eq!(
        std::fs::read_to_string(f.game.join("readme.txt")).unwrap(),
        "b readme"
    );
    std::fs::write(f.game.join("save.dat"), "save").unwrap();
    overlay::unmount(&f.game).await.unwrap();
    assert!(!overlay::is_mounted(&f.game));
    let mut expected = before.clone();
    assert_eq!(snapshot(&f.game), expected);
    overlay::settle(&f.game, &f.lib.written_dir(), &HashSet::new()).unwrap();
    expected.insert("save.dat".into(), "save".into());
    assert_eq!(snapshot(&f.game), expected);
}

#[test]
fn a_patch_is_installed_beside_its_mod_and_never_replaces_it() {
    let file = |file_id, addon| {
        let mut m = entry("Odin");
        m.id = format!("odin-{file_id}");
        m.source = crate::ModSource::Nexus {
            domain: "skyrimspecialedition".into(),
            mod_id: 46000,
            file_id,
        };
        m.addon = addon;
        m
    };
    let mut list = crate::ModList::default();
    list.mods.push(file(1, false));
    assert!(list.replaced_by(&file(2, true)).is_none());
    list.mods.insert(0, file(2, true));
    let replaced = |e| list.replaced_by(&e).map(|m| m.id.as_str());
    assert_eq!(replaced(file(3, false)), Some("odin-1"));
    assert_eq!(replaced(file(2, true)), Some("odin-2"));
}

#[test]
fn deploy_method_deserializes_legacy_links_and_new_modes() {
    use crate::DeployMethod;
    let legacy: DeployMethod = serde_json::from_str("\"links\"").unwrap();
    assert_eq!(legacy, DeployMethod::Hardlinks);
    for (raw, expected) in [
        ("\"auto\"", DeployMethod::Auto),
        ("\"vfs\"", DeployMethod::Vfs),
        ("\"hardlinks\"", DeployMethod::Hardlinks),
        ("\"symlinks\"", DeployMethod::Symlinks),
    ] {
        let parsed: DeployMethod = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed, expected);
    }
}

#[test]
fn deploy_to_root_shifts_storage_and_restores_exact_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game");
    std::fs::create_dir_all(game.join("Data")).unwrap();
    std::fs::write(game.join("Data/Skyrim.esm"), b"esm").unwrap();

    let lib = ModLibrary::new(tmp.path().join("mods"));
    let mut list = ModList::default();
    let app = irori_settings_schema::AppSettings::default();
    let staging = lib.staging().unwrap();
    let tree = staging.path().join("tree");
    std::fs::create_dir_all(tree.join("Data/SKSE")).unwrap();
    std::fs::write(tree.join("Data/SKSE/skse64_loader.exe"), b"exe").unwrap();
    std::fs::write(tree.join("Data/d3dx9_42.dll"), b"dll").unwrap();
    let id = lib
        .add(&mut list, &tree, entry("RootMod"), None, &app)
        .unwrap();

    assert!(
        lib.set_deploy_to_root(&mut list, &id, &game, true, &app)
            .unwrap()
    );
    let m = list.get(&id).unwrap();
    assert!(m.deploy_to_root);
    assert_eq!(m.root_strip_prefix.as_deref(), Some("Data"));
    let mut idx = lib.index(&id).unwrap();
    idx.sort();
    assert_eq!(idx, vec!["SKSE/skse64_loader.exe", "d3dx9_42.dll"]);

    // Toggling off restores exact Data/ prefix.
    assert!(
        lib.set_deploy_to_root(&mut list, &id, &game, false, &app)
            .unwrap()
    );
    let m = list.get(&id).unwrap();
    assert!(!m.deploy_to_root);
    assert_eq!(m.root_strip_prefix, None);
    let mut idx2 = lib.index(&id).unwrap();
    idx2.sort();
    assert_eq!(
        idx2,
        vec!["Data/SKSE/skse64_loader.exe", "Data/d3dx9_42.dll"]
    );
}

#[test]
fn promote_written_creates_and_replaces_tool_output_mod() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = ModLibrary::new(tmp.path().join("mods"));
    let mut list = ModList::default();
    let app = irori_settings_schema::AppSettings::default();

    std::fs::create_dir_all(lib.written_dir().join("Data/meshes")).unwrap();
    std::fs::write(lib.written_dir().join("Data/meshes/out1.hkx"), b"v1").unwrap();

    let (first_id, count) = lib
        .promote_written(&mut list, "Pandora", &app)
        .unwrap()
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(lib.written_files(), 0);
    assert_eq!(list.mods.len(), 1);
    assert_eq!(list.mods[0].name, "Pandora Output");

    // Second run updates the same output mod in place rather than duplicating.
    std::fs::create_dir_all(lib.written_dir().join("Data/meshes")).unwrap();
    std::fs::write(lib.written_dir().join("Data/meshes/out2.hkx"), b"v2").unwrap();
    let (second_id, count2) = lib
        .promote_written(&mut list, "Pandora", &app)
        .unwrap()
        .unwrap();
    assert_eq!(count2, 1);
    assert_ne!(first_id, second_id);
    assert_eq!(list.mods.len(), 1);
    assert_eq!(list.mods[0].name, "Pandora Output");
    assert_eq!(lib.index(&second_id).unwrap(), vec!["Data/meshes/out2.hkx"]);
}

#[cfg(target_os = "linux")]
#[test]
fn deploy_symlinks_with_case_aliases_cleans_up_completely() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game");
    std::fs::create_dir_all(game.join("Data")).unwrap();
    std::fs::write(game.join("Data/Skyrim.esm"), b"esm").unwrap();

    let lib = ModLibrary::new(tmp.path().join("mods"));
    let mut list = ModList::default();
    let app = irori_settings_schema::AppSettings::default();
    let staging = lib.staging().unwrap();
    let tree = staging.path().join("tree");
    std::fs::create_dir_all(tree.join("Data/Meshes")).unwrap();
    std::fs::write(tree.join("Data/Meshes/test.nif"), b"nif").unwrap();
    lib.add(&mut list, &tree, entry("MeshMod"), None, &app)
        .unwrap();

    let layers = lib.layers(&list).unwrap();
    let manifest = lib.manifest_file();
    let deployed = deploy::deploy_links_with_kinds(
        &game,
        &layers,
        &manifest,
        &[LinkKind::Symbolic, LinkKind::Copy],
        true,
    )
    .unwrap();
    assert!(
        deployed
            .files
            .iter()
            .all(|f| f.how == Some(LinkKind::Symbolic))
    );
    assert!(deployed.case_aliases.contains(&"data".to_string()));
    assert!(
        game.join("data")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );

    deploy::undeploy(&manifest, &lib.written_dir(), &app).unwrap();
    assert!(game.join("data").symlink_metadata().is_err());
    assert!(!game.join("Data/Meshes").exists());
    assert!(game.join("Data/Skyrim.esm").is_file());
}
