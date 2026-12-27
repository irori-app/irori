use super::*;

#[test]
fn auto_wrap_preserves_group_boundaries_and_manual_bars_do_not_wrap() {
    let mut p = Profile {
        orientation: HudOrientation::Horizontal,
        gpu_stats: true,
        gpu_temp: true,
        vram: true,
        cpu_stats: true,
        ram: true,
        fps: true,
        frametime: true,
        frame_timing: true,
        ungrouped: false,
        ..Default::default()
    };
    let rows = layout(&p, &LinuxHudEnv::default(), None);
    let manual = bar_plan(&p, &rows, 350);
    assert!(manual.overflow);
    assert!(manual.row_starts.is_empty());
    let config: Value = serde_json::from_str(&preview_config(&p, None)).unwrap();
    let table = config["windows"][0]["table"]["rows"].as_array().unwrap();
    assert_eq!(table.len(), 2);
    assert_eq!(table[1][0]["colspan"], table[0].as_array().unwrap().len());
    p.next_auto_wrap = true;
    let narrow = bar_plan(&p, &rows, 350);
    assert!(!narrow.row_starts.is_empty());
    assert!(
        narrow
            .row_starts
            .iter()
            .all(|i| !matches!(rows[*i].id, 4 | 5))
    );
    assert!(bar_plan(&p, &rows, 8192).row_starts.is_empty());
}

#[test]
fn next_groups_and_individual_readings_roundtrip() {
    let mut p = Profile {
        gpu_stats: true,
        gpu_junction_temp: true,
        gpu_mem_temp: true,
        gpu_temp: false,
        vram: true,
        fps: true,
        frametime: true,
        fps_use_label: false,
        frame_timing: true,
        ungrouped: false,
        ..Default::default()
    };
    let env = LinuxHudEnv::default();
    let rows = layout(&p, &env, None);
    assert!(
        rows.iter()
            .any(|r| r.cells.iter().map(|c| c.id).eq([16, 18]))
    );
    assert!(
        rows.iter()
            .any(|r| r.cells.iter().map(|c| c.id).eq([22, 23]))
    );
    assert!(
        rows.iter()
            .any(|r| r.label == "VULKAN" && r.cells.iter().map(|c| c.id).eq([30, 31]))
    );
    let doc: Value = serde_json::from_str(&preview_config(&p, None)).unwrap();
    let out = doc["windows"][0]["table"]["rows"].as_array().unwrap();
    assert_eq!(out.last().unwrap()[0]["colspan"], 3);
    p.ungrouped = true;
    move_metric(&mut p, 18, 16);
    assert_eq!(layout(&p, &env, None)[0].id, 18);
    p.ungrouped = false;
    assert_eq!(layout(&p, &env, None)[0].cells[0].id, 16);
    let mut p: Profile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    p.ungrouped = true;
    assert_eq!(layout(&p, &env, None)[0].id, 18);
}
