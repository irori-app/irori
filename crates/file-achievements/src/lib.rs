#![forbid(unsafe_code)]
//! Achievements that games keep in their own files: the unlocks Steam API
//! emulators (Goldberg, gbe_fork, CODEX and RUNE) record for DRM-free and
//! offline copies, local trophy and achievement sets written by console
//! emulators ([`emulators`]: RPCS3, shadPS4, and Xenia), and local unlock
//! files written by ReXGlue Xbox 360 PC recompilations ([`rexglue`]).

mod bounded;
pub mod catalogue;
mod config;
pub mod discover;
pub mod emulators;
pub mod formats;
pub mod index;
mod locations;
mod lookup;
pub mod rexglue;
pub mod watch;

use std::path::{Path, PathBuf};

use irori_core::util::rfc3339_from_unix;
use irori_core::{Achievement, AchievementGroup, Runner};
use irori_steam_api::AchievementSchema;
use irori_steam_api::achievements::icon_url;

use formats::Unlocks;

/// The per-game setting holding the app id the user chose.
pub const APP_ID_KEY: &str = "iroriSteamAppId";

/// Whether games of `runner` can have achievements in their files: those
/// Irori starts from their own program.
pub fn applies_to(runner: Runner) -> bool {
    matches!(
        runner,
        Runner::Sideload
            | Runner::Gog
            | Runner::Itch
            | Runner::GameJolt
            | Runner::Legendary
            | Runner::Nile
            | Runner::Zoom
    )
}

/// Steam's definitions as achievements without unlocks.
pub fn from_schema(app_id: u32, schema: &AchievementSchema) -> Vec<Achievement> {
    schema
        .achievements
        .iter()
        .map(|d| Achievement {
            id: d.internal_name.clone(),
            key: d.internal_name.clone(),
            visible: !d.hidden,
            name: d.localized_name.clone(),
            description: d.localized_desc.clone(),
            image_unlocked: icon_url(app_id, &d.icon),
            image_locked: icon_url(app_id, &d.icon_gray),
            rarity: d.player_percent_unlocked,
            group: schema.group_of(d).map(|g| AchievementGroup {
                id: g.groupid.to_string(),
                name: g.localized_name.clone(),
                dlc_app_id: (g.dlcappid > 0).then(|| g.dlcappid.to_string()),
                order: g.order,
                ..Default::default()
            }),
            ..Default::default()
        })
        .collect()
}

/// `definitions` with the emulator's unlocks applied.
pub fn apply_unlocks(mut definitions: Vec<Achievement>, unlocks: &Unlocks) -> Vec<Achievement> {
    let mut index = std::collections::HashMap::with_capacity(unlocks.len());
    for (name, u) in unlocks {
        index
            .entry(name.to_ascii_lowercase())
            .and_modify(|old: &mut formats::LocalUnlock| *old = old.merge(*u))
            .or_insert(*u);
    }
    for a in &mut definitions {
        a.unlocked_at = None;
        a.progress = None;
        let Some(u) = index.get(&a.id.to_ascii_lowercase()) else {
            continue;
        };
        if u.earned {
            a.unlocked_at = Some(
                rfc3339_from_unix(u.time as i64)
                    .filter(|_| u.time > 0)
                    .unwrap_or_default(),
            );
        } else {
            a.progress = u.progress;
        }
    }
    definitions
}

/// The executable Irori starts for a game: the chosen one, else the
/// store's, relative to the install folder unless absolute.
pub fn executable(install_dir: &Path, chosen: &str, store: &str) -> Option<PathBuf> {
    let exe = if chosen.trim().is_empty() {
        store
    } else {
        chosen
    };
    let exe = exe.trim();
    if exe.is_empty() {
        return None;
    }
    let path = Path::new(exe);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        install_dir.join(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use formats::LocalUnlock;
    use irori_steam_api::GameAchievement;

    #[test]
    fn only_games_irori_starts_itself() {
        for r in [
            Runner::Sideload,
            Runner::Gog,
            Runner::Itch,
            Runner::Legendary,
            Runner::Nile,
            Runner::Zoom,
        ] {
            assert!(applies_to(r.clone()), "{r:?}");
        }
        for r in [Runner::Steam, Runner::Emulation, Runner::Launchers] {
            assert!(!applies_to(r.clone()), "{r:?}");
        }
    }

    #[test]
    fn merges_the_schema_with_the_unlocks() {
        let defs = vec![
            GameAchievement {
                internal_name: "ACH_WIN".into(),
                localized_name: "Winner".into(),
                icon: "a.jpg".into(),
                icon_gray: "b.jpg".into(),
                player_percent_unlocked: 12.5,
                ..Default::default()
            },
            GameAchievement {
                internal_name: "ACH_GRIND".into(),
                localized_name: "Grinder".into(),
                hidden: true,
                ..Default::default()
            },
            GameAchievement {
                internal_name: "ACH_NONE".into(),
                ..Default::default()
            },
        ];
        let unlocks = Unlocks::from([
            (
                "ach_win".to_string(),
                LocalUnlock {
                    earned: true,
                    time: 1_700_000_000,
                    progress: None,
                },
            ),
            (
                "ACH_GRIND".to_string(),
                LocalUnlock {
                    earned: false,
                    time: 0,
                    progress: Some(0.3),
                },
            ),
            (
                "ACH_UNKNOWN".to_string(),
                LocalUnlock {
                    earned: true,
                    ..Default::default()
                },
            ),
        ]);
        let schema = AchievementSchema {
            achievements: defs,
            groups: Vec::new(),
        };
        let list = apply_unlocks(from_schema(480, &schema), &unlocks);
        assert_eq!(list.len(), 3);
        assert_eq!(
            list[0].unlocked_at.as_deref(),
            rfc3339_from_unix(1_700_000_000).as_deref()
        );
        assert_eq!(list[0].image_unlocked, icon_url(480, "a.jpg"));
        assert_eq!(list[0].rarity, 12.5);
        assert!(!list[1].is_unlocked());
        assert!(!list[1].visible);
        assert_eq!(list[1].progress, Some(0.3));
        assert!(!list[2].is_unlocked());

        let bare = apply_unlocks(discover::bare_definitions(&unlocks), &unlocks);
        assert_eq!(bare.len(), 3);
        let unknown = bare.iter().find(|a| a.id == "ACH_UNKNOWN").unwrap();
        assert_eq!(unknown.unlocked_at.as_deref(), Some(""));
    }

    #[test]
    fn resolves_the_executable() {
        let dir = Path::new("/games/x");
        assert_eq!(
            executable(dir, "", "bin/game.exe"),
            Some(dir.join("bin/game.exe"))
        );
        let chosen = if cfg!(windows) {
            "C:\\other\\run.exe"
        } else {
            "/other/run.exe"
        };
        assert_eq!(
            executable(dir, chosen, "bin/game.exe"),
            Some(PathBuf::from(chosen))
        );
        assert_eq!(executable(dir, " ", ""), None);
    }
}
