use super::*;
use irori_core::Runner;

#[test]
fn a_shelf_miss_is_still_eligible_when_the_item_becomes_focused() {
    let mut cache = Trailers::default();
    let id = GameId::new(Runner::Steam, "9");
    assert!(cache.needs_lookup(&id, false));
    cache.remember(id.clone(), false, None);
    assert!(!cache.needs_lookup(&id, false));
    assert!(cache.needs_lookup(&id, true));
    cache.remember(
        id.clone(),
        true,
        Some("https://example.invalid/movie".into()),
    );
    cache.cancel();
    assert!(cache.cached(&id).is_some());
    assert!(!cache.needs_lookup(&id, true));
}

#[test]
fn cancellation_isnt_a_negative_result_and_the_url_cache_is_bounded() {
    let mut cache = Trailers::default();
    let id = GameId::new(Runner::Steam, "9");
    cache.cancel();
    assert!(cache.needs_lookup(&id, true));
    cache.remember(id.clone(), true, None);
    assert!(!cache.needs_lookup(&id, true));
    for i in 0..MAX_URL_CACHE + 1 {
        cache.remember(GameId::new(Runner::Steam, i.to_string()), false, None);
    }
    assert!(cache.done.len() <= MAX_URL_CACHE);
}
