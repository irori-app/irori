use super::*;

#[test]
fn formats_art_cache_limit_labels() {
    crate::i18n::register();
    assert_eq!(art_cache_limit_label(0), "No limit");
    assert_eq!(art_cache_limit_label(512), "512 MB");
    assert_eq!(art_cache_limit_label(2048), "2 GB");
    assert_eq!(art_cache_limit_label(4096), "4 GB");
    assert_eq!(art_cache_limit_label(768), "768 MB");
}
