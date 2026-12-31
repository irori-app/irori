//! User library data, snapshots, smart categories, search index, play
//! journal, sessions, play status, field rules, backup path remapping,
//! status registry, and multi-account store wrapper for Irori.

#![forbid(unsafe_code)]

pub mod accounts;
pub mod backup_paths;
pub mod copies;
pub mod extension_library;
pub mod field_rules;
pub mod journal;
pub mod library;
pub use irori_service_types as service_types;
pub use irori_service_types::play_status;
pub mod related;
pub mod search;
pub mod sessions;
pub mod settings;
pub mod settings_migration;
pub mod smart_categories;
pub mod status;
pub mod userdata;
pub mod userdata_collections;

pub use accounts::{MakeSlot, MultiAccountStore, SlotDirs};
pub use backup_paths::Remap;
pub use journal::{Journal, JournalEntry, LeftOff};
pub use library::{
    LibraryFilter, LibrarySnapshot, LibrarySort, ScoreProvider, StoreFilter, parse_date_time,
    recent_activity,
};
pub use play_status::{EffectiveStatus, PlayStatus, PlayStatusRecord, StatusChange, StatusHistory};
pub use sessions::{Session, SessionPrecision};
pub use settings::SettingsService;
pub use smart_categories::{
    AchievementStatus, CategoryIndex, CategoryLook, CategoryRef, Condition, HltbTimes, Match, Rule,
    SmartCategory,
};
pub use status::StatusRegistry;
pub use userdata::{BulkSnapshot, RemovedGame, UserData, UserDataService, carry_over_playtime};
pub use userdata_collections::CollectionMergeSummary;
