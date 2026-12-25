use super::*;

/// A Skyrim SE plugin: a `TES4` header record naming its masters.
#[cfg(feature = "loot")]
fn plugin(masters: &[&str]) -> Vec<u8> {
    fn field(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend_from_slice(kind);
        out.extend_from_slice(&u16::try_from(data.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(data);
    }
    let mut fields = Vec::new();
    let mut header = 1.7_f32.to_le_bytes().to_vec();
    header.extend_from_slice(&[0; 8]);
    field(&mut fields, b"HEDR", &header);
    for master in masters {
        field(&mut fields, b"MAST", format!("{master}\0").as_bytes());
        field(&mut fields, b"DATA", &[0; 8]);
    }
    let mut out = b"TES4".to_vec();
    out.extend_from_slice(&u32::try_from(fields.len()).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&fields);
    out
}

#[cfg(feature = "loot")]
#[test]
fn a_plugin_loads_after_its_master() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let game = tmp.path().join("game");
    let data = game.join("Data");
    let mods = tmp.path().join("mods");
    let places = Places {
        local_app_data: tmp.path().join("local"),
        documents: tmp.path().join("documents"),
    };
    for dir in [&data, &mods, &places.local_app_data] {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(data.join("Skyrim.esm"), plugin(&[]))?;
    std::fs::write(mods.join("patch.esp"), plugin(&["Skyrim.esm", "base.esp"]))?;
    std::fs::write(mods.join("base.esp"), plugin(&["Skyrim.esm"]))?;
    let masterlist = Masterlist {
        list: tmp.path().join("masterlist.yaml"),
        prelude: tmp.path().join("prelude.yaml"),
    };
    std::fs::write(&masterlist.list, "plugins: []\n")?;
    std::fs::write(&masterlist.prelude, "common: []\n")?;

    let sorted = sort(
        Game::SkyrimSe,
        &game,
        &data,
        &places,
        None,
        &[mods.join("patch.esp"), mods.join("base.esp")],
        &masterlist,
    )?;
    assert_eq!(sorted, ["base.esp", "patch.esp"]);
    Ok(())
}

#[test]
fn plugins_new_since_the_sort_load_last() {
    let list = |names: &[&str]| names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>();
    assert_eq!(
        in_sorted_order(
            list(&["new.esp", "A.esp", "b.esp"]),
            &list(&["b.esp", "a.esp"])
        ),
        list(&["b.esp", "A.esp", "new.esp"])
    );
    assert_eq!(
        in_sorted_order(list(&["b.esp", "a.esp"]), &[]),
        list(&["b.esp", "a.esp"])
    );
}

#[test]
fn mods_follow_their_plugins_and_the_rest_stay() {
    let mods = [
        ("a".to_string(), Some(2)),
        ("textures".to_string(), None),
        ("b".to_string(), Some(0)),
        ("c".to_string(), Some(1)),
    ];
    assert_eq!(mods_by_plugin_position(&mods), ["b", "textures", "c", "a"]);
}
