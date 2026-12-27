use irori_services_backups::sync::copies::{CopyKind, CopySize};

use super::size_text;

#[test]
fn size_text_omits_duplicate_held_bytes_and_handles_empty_and_pending() {
    crate::i18n::register();
    let empty = CopySize {
        kind: CopyKind::Backups,
        files: 0,
        bytes: 0,
        waiting_files: 0,
        waiting_bytes: 0,
    };
    assert!(!size_text(&empty).contains("0 B"));

    let all_sent = CopySize {
        kind: CopyKind::Saves,
        files: 1,
        bytes: 42 * 1024 * 1024,
        waiting_files: 0,
        waiting_bytes: 0,
    };
    let s = size_text(&all_sent);
    assert!(
        !s.contains("42"),
        "held bytes should live in legend only: {s}"
    );

    let pending = CopySize {
        kind: CopyKind::Screenshots,
        files: 5,
        bytes: 120 * 1024 * 1024,
        waiting_files: 2,
        waiting_bytes: 3 * 1024 * 1024,
    };
    let p = size_text(&pending);
    assert!(p.contains('5'), "file count missing: {p}");
    assert!(
        !p.contains("120"),
        "held bytes should live in legend only: {p}"
    );
}
