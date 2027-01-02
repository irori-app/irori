//! Permission declarations. Absent flags preserve the legacy manifest fingerprint.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const MIN_BACKGROUND_EVERY_SECS: u64 = 900;
pub const MIN_BACKGROUND_PLAYING_SECS: u64 = 10;
pub const MAX_BACKGROUND_PLAYING_SECS: u64 = 600;
pub const MAX_NETWORK_RATE_PER_SEC: u32 = 10;

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

macro_rules! perm_group {
    ($name:ident { $($field:ident : $ty:ty => $skip:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name {
            $(#[serde(skip_serializing_if = $skip)] pub $field: $ty,)+
        }
        impl $name { pub fn is_empty(&self) -> bool { is_default(self) } }
    };
}

macro_rules! str_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vm:meta])* $var:ident => $s:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        $(#[$meta])*
        pub enum $name { $($(#[$vm])* $var,)+ }
        impl $name {
            pub const fn as_str(self) -> &'static str { match self { $(Self::$var => $s,)+ } }
        }
    };
}

str_enum!(#[serde(rename_all = "snake_case")] LibraryReadScope {
    Games => "games", Playtime => "playtime", Activity => "activity", Art => "art",
    Notes => "notes", Paths => "paths", Hidden => "hidden", Emulators => "emulators",
});

str_enum!(#[serde(rename_all = "snake_case")] LibraryWriteScope {
    Status => "status", Categories => "categories", Structure => "structure", Metadata => "metadata",
    Favourite => "favourite", Rating => "rating", Notes => "notes", Achievements => "achievements",
    Unlocks => "unlocks", Playtime => "playtime", Art => "art", Hidden => "hidden",
    CreateLocal => "create_local", Remove => "remove",
});

str_enum!(#[serde(rename_all = "kebab-case")] #[derive(Default)] TlsPolicy {
    #[default] System => "system", PinFirstUse => "pin-first-use",
});

str_enum!(#[serde(rename_all = "snake_case")] FilePickKind { File => "file", Folder => "folder" });

str_enum!(FileAccess {
    #[serde(rename = "read")] Read => "read",
    #[serde(rename = "read-write")] ReadWrite => "read-write",
    #[serde(rename = "read+trash")] ReadTrash => "read+trash",
});

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum FileGrantTarget {
    #[default]
    SelfOnly,
    #[serde(rename = "self")]
    SelfTarget,
    Parent,
}
impl FileGrantTarget {
    pub const fn is_parent(self) -> bool {
        matches!(self, Self::Parent)
    }
    fn is_not_parent(&self) -> bool {
        !self.is_parent()
    }
}

perm_group!(LaunchPermissions { observe: bool => "std::ops::Not::not", hook: bool => "std::ops::Not::not", veto: bool => "std::ops::Not::not", control: bool => "std::ops::Not::not" });
perm_group!(UiPermissions { desktop: bool => "std::ops::Not::not", layout: bool => "std::ops::Not::not", notifications: bool => "std::ops::Not::not" });
perm_group!(AuthPermissions { web_login: bool => "std::ops::Not::not", oauth: bool => "std::ops::Not::not" });
perm_group!(ImagesPermissions { palette: bool => "std::ops::Not::not", render: bool => "std::ops::Not::not" });
perm_group!(BackgroundPermissions { every_secs: Option<u64> => "Option::is_none", while_playing: bool => "std::ops::Not::not", playing_secs: Option<u64> => "Option::is_none" });
perm_group!(PeerExtensionsPermissions { read: Vec<String> => "Vec::is_empty", run: Vec<String> => "Vec::is_empty", topics: Vec<String> => "Vec::is_empty" });
perm_group!(NetworkPermissions { rate_per_sec: Option<u32> => "Option::is_none", cookies: bool => "std::ops::Not::not", local_origins_from: Vec<String> => "Vec::is_empty", tls_policy: TlsPolicy => "is_default" });
perm_group!(FilesPermissions { picks: Vec<FilePickPermission> => "Vec::is_empty", export: bool => "std::ops::Not::not" });

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePickPermission {
    pub id: String,
    pub kind: FilePickKind,
    pub access: FileAccess,
    pub purpose: String,
    #[serde(default, skip_serializing_if = "FileGrantTarget::is_not_parent")]
    pub grant: FileGrantTarget,
}
impl FilePickPermission {
    pub fn diff_key(&self) -> String {
        let p = if self.grant.is_parent() {
            "parent:"
        } else {
            ""
        };
        format!("files.pick.{}:{p}{}", self.id, self.access.as_str())
    }
}

/// Default-deny capability manifest matching `crates/ext-host/src/manifest.rs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionPermissions {
    pub hosts: Vec<String>,
    pub library_read: bool,
    pub metadata_write: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub library_write: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub collections_read: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub collections_write: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub achievements_read: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub achievements_write: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sessions_read: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sessions_write: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub downloads_read: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub downloads_control: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub game_events: bool,
    pub pre_launch_hook: bool,
    pub store_adapter: bool,
    pub ui_slots: Vec<String>,
    pub kv: bool,
    pub secrets: bool,
    pub fs_read_roots: Vec<String>,
    pub launch_uri_schemes: Vec<String>,
    pub multi_account: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub library_read_scopes: Vec<LibraryReadScope>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub library_write_scopes: Vec<LibraryWriteScope>,
    #[serde(skip_serializing_if = "is_default")]
    pub launch: LaunchPermissions,
    #[serde(skip_serializing_if = "is_default")]
    pub background: BackgroundPermissions,
    #[serde(skip_serializing_if = "is_default")]
    pub extensions: PeerExtensionsPermissions,
    #[serde(skip_serializing_if = "is_default")]
    pub ui: UiPermissions,
    #[serde(skip_serializing_if = "is_default")]
    pub network: NetworkPermissions,
    #[serde(skip_serializing_if = "is_default")]
    pub files: FilesPermissions,
    #[serde(skip_serializing_if = "is_default")]
    pub auth: AuthPermissions,
    #[serde(skip_serializing_if = "is_default")]
    pub images: ImagesPermissions,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub system_hardware: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub optional_permissions: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub contributes_uri: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exposed_commands: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<crate::PublishedDataKeySpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_schema: Option<Box<crate::ExtensionSettingsSchema>>,
}

impl ExtensionPermissions {
    pub fn has_library_read(&self, scope: LibraryReadScope) -> bool {
        self.library_read_scopes.contains(&scope)
            || match scope {
                LibraryReadScope::Games | LibraryReadScope::Playtime => self.library_read,
                LibraryReadScope::Activity => self.library_read && self.sessions_read,
                _ => false,
            }
    }
    pub fn has_any_library_read(&self) -> bool {
        self.library_read || !self.library_read_scopes.is_empty()
    }
    pub fn has_library_write(&self, scope: LibraryWriteScope) -> bool {
        self.library_write_scopes.contains(&scope)
            || (self.has_library_read(LibraryReadScope::Games)
                && match scope {
                    LibraryWriteScope::Favourite | LibraryWriteScope::Rating => self.library_write,
                    LibraryWriteScope::Metadata => self.metadata_write,
                    LibraryWriteScope::Categories => self.collections_write,
                    LibraryWriteScope::Playtime => self.sessions_write,
                    LibraryWriteScope::Achievements => self.achievements_write,
                    _ => false,
                })
    }
    pub fn can_observe_launch(&self) -> bool {
        self.launch.observe || (self.game_events && self.library_read)
    }
    pub fn can_hook_launch(&self) -> bool {
        self.launch.hook || self.pre_launch_hook || self.launch.veto
    }
    pub fn can_veto_launch(&self) -> bool {
        self.launch.veto
    }
    pub fn can_control_launch(&self) -> bool {
        self.launch.control
    }
    pub fn can_read_downloads(&self) -> bool {
        self.downloads_read
    }
    pub fn can_control_downloads(&self) -> bool {
        self.downloads_control
    }
    pub fn can_read_collections(&self) -> bool {
        (self.collections_read && self.library_read)
            || self.library_read_scopes.contains(&LibraryReadScope::Games)
    }
    pub fn can_read_achievements(&self) -> bool {
        (self.achievements_read && self.library_read)
            || self.library_read_scopes.contains(&LibraryReadScope::Games)
    }
    pub fn can_read_sessions(&self) -> bool {
        (self.sessions_read && self.library_read)
            || self
                .library_read_scopes
                .contains(&LibraryReadScope::Activity)
    }

    pub fn validate_extended(&self) -> Result<()> {
        ensure!(
            self.background
                .every_secs
                .is_none_or(|e| e >= MIN_BACKGROUND_EVERY_SECS),
            "background.every_secs < {MIN_BACKGROUND_EVERY_SECS}"
        );
        ensure!(
            self.background
                .playing_secs
                .is_none_or(
                    |p| (MIN_BACKGROUND_PLAYING_SECS..=MAX_BACKGROUND_PLAYING_SECS).contains(&p)
                ),
            "invalid background.playing_secs"
        );
        ensure!(
            self.network
                .rate_per_sec
                .is_none_or(|r| (1..=MAX_NETWORK_RATE_PER_SEC).contains(&r)),
            "invalid network.rate_per_sec"
        );
        ensure!(self.files.picks.len() <= 16, "files.picks max 16");
        let mut pick_ids = std::collections::BTreeSet::new();
        for p in &self.files.picks {
            ensure!(
                crate::identifier(&p.id)
                    && pick_ids.insert(&p.id)
                    && !p.purpose.trim().is_empty()
                    && p.purpose.chars().count() <= 160
                    && !p.purpose.chars().any(char::is_control)
                    && (!p.grant.is_parent() || p.kind == FilePickKind::File),
                "invalid files.picks entry"
            );
        }
        ensure!(
            self.optional_permissions.len() <= 32
                && self
                    .optional_permissions
                    .iter()
                    .all(|k| (1..=64).contains(&k.len())
                        && k.bytes()
                            .all(|b| b.is_ascii_alphanumeric()
                                || matches!(b, b'.' | b'_' | b'-' | b':'))),
            "invalid optional_permissions"
        );
        crate::validate_data_specs(&self.data)?;
        if let Some(schema) = &self.settings_schema {
            schema.validate()?;
        }
        ensure!(
            self.exposed_commands.len() <= 32
                && self.exposed_commands.iter().all(|c| crate::identifier(c)),
            "invalid exposed_commands"
        );
        Ok(())
    }
}
