use super::*;
use crate::nav_sound::{self, Cue};
use irori_core::big_picture_prefs::NavSounds;
use std::time::Duration;

fn at(ms: u64) -> Pose {
    Pose::at(Scene::at(Duration::from_millis(ms), true, false))
}

#[test]
fn the_sword_lands_at_the_end_of_the_existing_launch_cue() {
    for style in [NavSounds::Soft, NavSounds::Classic] {
        let samples = nav_sound::samples(style, Cue::Launch, 1.);
        assert_eq!(samples.len() * 1000, 390 * nav_sound::RATE as usize);
    }
    assert!(nav_sound::samples(NavSounds::Off, Cue::Launch, 1.).is_empty());
    assert_eq!(at(150).sword, None);
    assert!(at(151).sword < at(300).sword);
    assert_eq!(at(389).tile, LOGS);
    assert!(at(389).sword.is_some());
    assert_eq!(at(390).sword, None);
    assert_eq!(at(390).tile, IGNITE);
    assert_eq!(at(495).tile, IGNITE + 1);
    assert_eq!(at(599).tile, IGNITE + 1);
    assert_eq!(at(600).tile, FIRE);
}

#[test]
fn a_late_or_resumed_frame_uses_elapsed_time_without_replaying_the_impact() {
    for i in 0..8 {
        let pose = at(600 + i * 100);
        assert_eq!(pose.tile, FIRE + i as usize);
        assert_eq!(pose.tile, at(600 + i * 100 + 800 * 30).tile);
        assert!(pose.sword.is_none() && pose.burning.is_some());
    }
    assert_eq!(at(1_400).tile, FIRE);
    assert_eq!(at(60_000).tile, FIRE + 2);
}

#[test]
fn hidden_and_reduced_motion_use_one_lit_frame_without_sparks() {
    for (active, reduced) in [(true, true), (false, true), (false, false)] {
        for ms in [0, 300, 390, 2_000, 56_021] {
            let scene = Scene::at(Duration::from_millis(ms), active, reduced);
            let pose = Pose::at(scene);
            assert_eq!(pose.tile, FIRE);
            assert!(scene.fps.is_none() && pose.sword.is_none() && pose.burning.is_none());
        }
    }
}

#[test]
fn compiled_sprites_fit_the_budget_and_have_non_overlapping_pixel_runs() {
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0;
    for runs in FRAMES {
        assert!(!runs.is_empty() && seen.insert(runs));
        bytes += std::mem::size_of_val(runs);
        let mut last = (0, 0);
        for &(left, right, y, color) in runs {
            assert!(left < right && right <= SIDE && y < SIDE);
            assert!(last <= (y, left));
            assert_ne!(color & 0xff, 0);
            last = (y, right);
        }
    }
    assert!(bytes < 512 * 1024);
}
