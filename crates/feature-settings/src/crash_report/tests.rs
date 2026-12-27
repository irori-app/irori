use super::*;

#[test]
fn formats_crash_timestamp_in_local_time() {
    crate::i18n::register();
    assert_eq!(format_crash_timestamp(0), None);
    let formatted = format_crash_timestamp(1_765_559_700).expect("valid unix timestamp");
    assert!(
        !formatted.contains("UTC"),
        "crash timestamp must use local time, got {formatted}"
    );
    assert!(
        formatted.contains(':'),
        "expected HH:MM in local crash timestamp, got {formatted}"
    );
}

#[test]
fn generates_unique_upload_names_per_crash_file() {
    let a = crash_upload_name(std::path::Path::new("/tmp/crash-1700000001.txt"));
    let b = crash_upload_name(std::path::Path::new("/tmp/crash-1700000002.txt"));
    assert_ne!(a, b);
    assert!(a.contains("crash-1700000001"));
    assert!(b.contains("crash-1700000002"));
}

#[test]
fn upload_description_reflects_home_redaction() {
    assert_eq!(
        upload_description_key(true),
        "settings.crash.upload_description_redacted"
    );
    assert_eq!(
        upload_description_key(false),
        "settings.crash.upload_description_raw"
    );
}
