//! Device-local friend pins. This state deliberately stays outside
//! AppSettings and library data, both of which can be exported or synced.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;

use anyhow::{Result, ensure};
use sha2::{Digest as _, Sha256};

use irori_core::{Paths, json_store};

const MAX_PER_ACCOUNT: usize = 256;
const MAX_TOTAL: usize = 2048;
// Even 2048 different owners and one friend each fit in 300 KiB.
const MAX_BYTES: u64 = 384 * 1024;

pub struct FriendPin {
    owner: String,
    contact: String,
}

impl FriendPin {
    pub fn steam(owner: u64, contact: u64) -> Option<Self> {
        Self::new("steam", &owner.to_string(), &contact.to_string())
    }

    pub fn xbox(owner: &str, contact: &str) -> Option<Self> {
        Self::new("xbox", owner, contact)
    }

    pub fn battle_net(owner: &str, contact: u64) -> Option<Self> {
        Self::new("battlenet", owner, &contact.to_string())
    }

    // Only stable IDs reach here, never names, account slots or session
    // generations. The contact digest also includes its owner's scope.
    fn new(store: &str, owner: &str, contact: &str) -> Option<Self> {
        let valid = |value: &str| !value.trim().is_empty() && value != "0" && value.len() <= 256;
        if !valid(owner) || !valid(contact) {
            return None;
        }
        let owner = Sha256::new()
            .chain_update(b"irori/friends/owner/v1\0")
            .chain_update(store)
            .chain_update([0])
            .chain_update(owner)
            .finalize();
        let contact = Sha256::new()
            .chain_update(b"irori/friends/contact/v1\0")
            .chain_update(owner)
            .chain_update(contact)
            .finalize();
        Some(Self {
            owner: format!("{owner:x}"),
            contact: format!("{contact:x}"),
        })
    }
}

#[derive(Clone, Default)]
pub struct FriendFavorites {
    pins: BTreeMap<String, BTreeSet<String>>,
    total: usize,
}

impl FriendFavorites {
    pub fn contains(&self, pin: &FriendPin) -> bool {
        self.pins
            .get(&pin.owner)
            .is_some_and(|set| set.contains(&pin.contact))
    }

    /// Allow removing a pin even at capacity. Never evict another account's pins.
    pub fn can_toggle(&self, pin: &FriendPin) -> bool {
        self.contains(pin)
            || (self.total < MAX_TOTAL
                && self
                    .pins
                    .get(&pin.owner)
                    .is_none_or(|set| set.len() < MAX_PER_ACCOUNT))
    }

    /// Returns whether the state changed.
    pub fn toggle(&mut self, pin: FriendPin) -> bool {
        if !self.can_toggle(&pin) {
            return false;
        }
        let set = self.pins.entry(pin.owner.clone()).or_default();
        if set.remove(&pin.contact) {
            self.total -= 1;
            if set.is_empty() {
                self.pins.remove(&pin.owner);
            }
        } else {
            set.insert(pin.contact);
            self.total += 1;
        }
        true
    }

    pub fn load() -> Result<Self> {
        Self::load_at(&Paths::get().state_dir().join("friend-favorites.json"))
    }

    pub fn save(&self) -> Result<()> {
        self.save_at(&Paths::get().state_dir().join("friend-favorites.json"))
    }

    fn load_at(path: &Path) -> Result<Self> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "oversized friend pins file"
        );
        let pins: BTreeMap<String, BTreeSet<String>> = serde_json::from_slice(&bytes)?;
        let digest = |s: &String| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        let total = pins.values().map(BTreeSet::len).sum::<usize>();
        ensure!(
            total <= MAX_TOTAL
                && pins.iter().all(|(owner, set)| {
                    digest(owner)
                        && !set.is_empty()
                        && set.len() <= MAX_PER_ACCOUNT
                        && set.iter().all(digest)
                }),
            "invalid friend pins"
        );
        Ok(Self { pins, total })
    }

    fn save_at(&self, path: &Path) -> Result<()> {
        json_store::write_compact(path, &self.pins)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_friend_pins_are_private_and_scoped_to_owner_and_store() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("pins.json");
        let mut pins = FriendFavorites::load_at(&path).unwrap();
        let owner = "12345678901234567";
        let contact = "98765432109876543";
        let pin = || FriendPin::xbox(owner, contact).unwrap();
        assert!(pins.toggle(pin()));
        pins.save_at(&path).unwrap();
        let serialized = std::fs::read_to_string(&path).unwrap();
        assert!(!serialized.contains(owner) && !serialized.contains(contact));
        let mut pins = FriendFavorites::load_at(&path).unwrap();
        assert!(pins.contains(&pin()));
        assert!(!pins.contains(&FriendPin::xbox("another", contact).unwrap()));
        assert!(!pins.contains(
            &FriendPin::steam(owner.parse().unwrap(), contact.parse().unwrap()).unwrap()
        ));
        assert!(!pins.contains(&FriendPin::battle_net(owner, contact.parse().unwrap()).unwrap()));
        assert!(pins.toggle(pin()));
        pins.save_at(&path).unwrap();
        let empty = FriendFavorites::load_at(&path).unwrap();
        assert!(!empty.contains(&pin()));
        assert!(empty.pins.is_empty());
        assert!(FriendPin::xbox("", contact).is_none());
        assert!(FriendPin::steam(0, 42).is_none());
        assert!(FriendPin::battle_net(owner, 0).is_none());
    }

    #[test]
    fn limits_keep_earlier_pins_and_allow_unpinning() {
        let mut pins = FriendFavorites::default();
        for owner in 1..=(MAX_TOTAL / MAX_PER_ACCOUNT) as u64 {
            for id in 1..=MAX_PER_ACCOUNT as u64 {
                assert!(pins.toggle(FriendPin::steam(owner, id).unwrap()));
            }
            assert!(!pins.toggle(FriendPin::steam(owner, 999).unwrap()));
        }
        assert!(!pins.toggle(FriendPin::xbox("7", "13").unwrap()));
        assert!(pins.contains(&FriendPin::steam(1, 1).unwrap()));
        assert!(pins.toggle(FriendPin::steam(1, 1).unwrap()));
        assert!(pins.toggle(FriendPin::xbox("7", "13").unwrap()));
    }

    #[test]
    fn invalid_or_oversized_files_do_not_become_a_writable_empty_list() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("pins.json");
        std::fs::write(&path, br#"{"account":["name"]}"#).unwrap();
        assert!(FriendFavorites::load_at(&path).is_err());
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(FriendFavorites::load_at(&path).is_err());
    }
}
