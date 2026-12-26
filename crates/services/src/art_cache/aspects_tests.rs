use super::*;

fn hex_digest(n: usize) -> String {
    format!("{n:024x}")
}

#[test]
fn aspects_round_trip_and_reject_invalid_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut map = HashMap::new();
    map.insert(hex_digest(1), 1.5);
    map.insert(hex_digest(2), 1240.0 / 3840.0);
    map.insert("short".to_string(), 1.0);
    map.insert(hex_digest(3), 0.0);
    map.insert(hex_digest(4), -1.2);
    map.insert(hex_digest(5), f32::NAN);
    map.insert(hex_digest(6), f32::INFINITY);

    save_aspects_to(dir.path(), &map).expect("save aspects");
    let loaded = load_aspects_from(dir.path());
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded.get(&hex_digest(1)), Some(&1.5));
    assert!((loaded[&hex_digest(2)] - (1240.0 / 3840.0)).abs() < 1e-6);
}

#[test]
fn missing_file_returns_empty_map() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(load_aspects_from(dir.path()).is_empty());
}

#[test]
fn sanitize_enforces_entry_cap() {
    let map: HashMap<String, f32> = (0..(MAX_ASPECT_ENTRIES + 64))
        .map(|i| (hex_digest(i), 1.5))
        .collect();
    let cleaned = sanitize(map);
    assert_eq!(cleaned.len(), MAX_ASPECT_ENTRIES);
}
