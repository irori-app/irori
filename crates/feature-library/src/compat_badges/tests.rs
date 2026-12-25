use super::*;
use crate::filter::tests::game;

#[test]
fn badge_extracts_visible_tier_and_deck_verified() {
    assert_eq!(
        CompatBadge::from_compat(&SteamCompat {
            protondb: Some(ProtonDbTier::Pending),
            steam_deck: Some(SteamDeckCompat::Playable),
        }),
        None
    );
    assert_eq!(
        CompatBadge::from_compat(&SteamCompat {
            protondb: Some(ProtonDbTier::Unknown),
            steam_deck: Some(SteamDeckCompat::Verified),
        }),
        Some(CompatBadge {
            tier: None,
            deck_verified: true,
        })
    );
    assert_eq!(
        CompatBadge::from_compat(&SteamCompat {
            protondb: Some(ProtonDbTier::Platinum),
            steam_deck: Some(SteamDeckCompat::Verified),
        }),
        Some(CompatBadge {
            tier: Some(ProtonDbTier::Platinum),
            deck_verified: true,
        })
    );
}

#[test]
fn queue_caps_concurrency_deduplicates_and_skips_installed() {
    let mut q = CompatQueue::default();
    let installed = game(Runner::Gog, "1", "Installed", true);
    let a = game(Runner::Gog, "2", "A", false);
    let b = game(Runner::Gog, "3", "B", false);
    let c = game(Runner::Gog, "4", "C", false);
    let rom = game(Runner::Emulation, "5", "ROM", false);

    assert!(!q.request(&installed, false));
    assert!(!q.request(&rom, true));
    assert!(q.request(&a, false));
    assert!(!q.request(&a, false), "already queued");
    assert!(q.request(&b, false));
    assert!(q.request(&c, false));
    assert_eq!(q.pending_count(), 3);

    let (gen1, batch) = q.take_next();
    assert_eq!(batch.len(), MAX_CONCURRENT);
    // LIFO prioritizes the most recently painted (currently visible) games.
    assert_eq!(batch[0].id(), c.id());
    assert_eq!(batch[1].id(), b.id());
    assert_eq!(q.in_flight_count(), MAX_CONCURRENT);
    assert_eq!(q.pending_count(), 1);
    assert!(!q.request(&c, false), "already in flight");

    // Taking again while full yields nothing.
    assert!(q.take_next().1.is_empty());

    // Finishing one frees a slot for `a` and caches `c`.
    assert!(q.finish(
        gen1,
        &c.id(),
        Some(SteamCompat {
            protondb: Some(ProtonDbTier::Gold),
            steam_deck: None,
        })
    ));
    assert_eq!(
        q.get(&c.id()),
        Some(CompatBadge {
            tier: Some(ProtonDbTier::Gold),
            deck_verified: false,
        })
    );
    assert!(!q.request(&c, false), "already cached");

    let (_, next) = q.take_next();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].id(), a.id());
}

#[test]
fn offline_misses_do_not_poison_cache_once_back_online() {
    let mut q = CompatQueue::default();
    let a = game(Runner::Steam, "100", "A", false);
    assert!(q.request(&a, false));
    let (gen1, batch) = q.take_next();
    assert_eq!(batch.len(), 1);
    assert!(q.finish_offline(gen1, &a.id()));
    // While still offline, does not re-queue in a loop.
    assert!(!q.request(&a, false));
    assert_eq!(q.get(&a.id()), None);

    // Returning online clears offline skips so the game can be fetched.
    q.clear_offline_skips();
    assert!(q.request(&a, false));
}

#[test]
fn pending_queue_caps_size_and_evicts_oldest_unseen() {
    let mut q = CompatQueue::default();
    for i in 0..(MAX_PENDING + 10) {
        let g = game(Runner::Steam, &i.to_string(), "G", false);
        assert!(q.request(&g, false));
    }
    assert_eq!(q.pending_count(), MAX_PENDING);
    // Oldest scrolled-past game ("0") was evicted and can be re-requested.
    let oldest = game(Runner::Steam, "0", "G", false);
    assert!(q.request(&oldest, false));
    // Most recently requested game comes out first.
    let (_, batch) = q.take_next();
    assert_eq!(batch[0].id(), oldest.id());
}

#[test]
fn cancel_all_drops_pending_and_ignores_stale_results() {
    let mut q = CompatQueue::default();
    let a = game(Runner::Steam, "10", "A", false);
    let b = game(Runner::Steam, "20", "B", false);
    let c = game(Runner::Steam, "30", "C", false);
    q.request(&a, false);
    q.request(&b, false);
    q.request(&c, false);
    let (old_gen, batch) = q.take_next();
    assert_eq!(batch.len(), 2);

    q.cancel_all();
    assert_eq!(q.in_flight_count(), 0);
    assert_eq!(q.pending_count(), 0);

    // Late completion from before cancel is ignored.
    assert!(!q.finish(
        old_gen,
        &a.id(),
        Some(SteamCompat {
            protondb: Some(ProtonDbTier::Platinum),
            steam_deck: None,
        })
    ));
    assert_eq!(q.get(&a.id()), None);
}

#[test]
fn cache_evicts_oldest_entries_at_cap() {
    let mut q = CompatQueue::default();
    for i in 0..(MAX_ENTRIES + 5) {
        let g = game(Runner::Steam, &i.to_string(), "G", false);
        q.request(&g, false);
        let (gen_id, _) = q.take_next();
        q.finish(gen_id, &g.id(), None);
    }
    assert_eq!(q.entries.len(), MAX_ENTRIES);
    assert!(!q.entries.contains_key(&GameId::new(Runner::Steam, "0")));
    let last = (MAX_ENTRIES + 4).to_string();
    assert!(
        q.entries
            .contains_key(&GameId::new(Runner::Steam, last.as_str()))
    );
}
