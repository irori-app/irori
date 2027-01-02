//! Permission declarations. Absent flags preserve the legacy manifest fingerprint.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

/// Minimum allowed periodic background interval (15 minutes).
pub const MIN_BACKGROUND_EVERY_SECS: u64 = 900;
/// Minimum allowed playing-tick interval (10 seconds).
pub const MIN_BACKGROUND_PLAYING_SECS: u64 = 10;
/// Maximum allowed playing-tick interval (10 minutes).
pub const MAX_BACKGROUND_PLAYING_SECS: u64 = 600;
/// Maximum allowed outbound HTTP requests per second per extension.
pub const MAX_NETWORK_RATE_PER_SEC: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryReadScope {
    Games,
    Playtime,
    Activity,
    Art,
    Notes,
    Paths,
    Hidden,
    Emulators,
}

impl LibraryReadScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Games => "games",
            Self::Playtime => "playtime",
            Self::Activity => "activity",
            Self::Art => "art",
            Self::Notes => "notes",
            Self::Paths => "paths",
            Self::Hidden => "hidden",
            Self::Emulators => "emulators",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryWriteScope {
    Status,
    Categories,
    Structure,
    Metadata,
    Favourite,
    Rating,
    Notes,
    Achievements,
    Unlocks,
    Playtime,
    Art,
    Hidden,
    CreateLocal,
    Remove,
}

impl LibraryWriteScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Categories => "categories",
            Self::Structure => "structure",
            Self::Metadata => "metadata",
            Self::Favourite => "favourite",
            Self::Rating => "rating",
            Self::Notes => "notes",
            Self::Achievements => "achievements",
            Self::Unlocks => "unlocks",
            Self::Playtime => "playtime",
            Self::Art => "art",
            Self::Hidden => "hidden",
            Self::CreateLocal => "create_local",
            Self::Remove => "remove",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPermissions {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub observe: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hook: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub veto: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub control: bool,
}

impl LaunchPermissions {
    pub fn is_empty(&self) -> bool {
        !self.observe && !self.hook && !self.veto && !self.control
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundPermissions {
    /// Periodic background tick interval in seconds (>= 900).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_secs: Option<u64>,
    /// Allow `every_secs` ticks to run even while a game is playing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub while_playing: bool,
    /// In-game polling interval in seconds (`10..=600`), active only while visible games run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing_secs: Option<u64>,
}

impl BackgroundPermissions {
    pub fn is_empty(&self) -> bool {
        self.every_secs.is_none() && !self.while_playing && self.playing_secs.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerExtensionsPermissions {
    /// Extensions whose `expose: true` published data this extension may read (`id` or `id@semver`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<String>,
    /// Extensions whose `expose: true` commands this extension may invoke (`id` or `id@semver`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run: Vec<String>,
    /// Extensions whose emitted `ext.topic` events this extension may observe (`id` or `id@semver`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
}

impl PeerExtensionsPermissions {
    pub fn is_empty(&self) -> bool {
        self.read.is_empty() && self.run.is_empty() && self.topics.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPermissions {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desktop: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub layout: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notifications: bool,
}

impl UiPermissions {
    pub fn is_empty(&self) -> bool {
        !self.desktop && !self.layout && !self.notifications
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TlsPolicy {
    #[default]
    System,
    PinFirstUse,
}

impl TlsPolicy {
    fn is_system(&self) -> bool {
        *self == Self::System
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::PinFirstUse => "pin-first-use",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkPermissions {
    /// Outbound HTTP rate limit (requests/sec, default 1, max 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_per_sec: Option<u32>,
    /// Host-sealed cookie jar for allowed hosts (never exposed to JS).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cookies: bool,
    /// Settings field IDs (`local_origin`) whose user-entered LAN/Tailscale origins are permitted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_origins_from: Vec<String>,
    /// TLS validation policy for `http.local`.
    #[serde(default, skip_serializing_if = "TlsPolicy::is_system")]
    pub tls_policy: TlsPolicy,
}

impl NetworkPermissions {
    pub fn is_empty(&self) -> bool {
        self.rate_per_sec.is_none()
            && !self.cookies
            && self.local_origins_from.is_empty()
            && self.tls_policy == TlsPolicy::System
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilePickKind {
    File,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FileAccess {
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "read-write")]
    ReadWrite,
    #[serde(rename = "read+trash")]
    ReadTrash,
}

impl FileAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::ReadWrite => "read-write",
            Self::ReadTrash => "read+trash",
        }
    }
}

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

    fn is_default(&self) -> bool {
        !self.is_parent()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePickPermission {
    pub id: String,
    pub kind: FilePickKind,
    pub access: FileAccess,
    pub purpose: String,
    #[serde(default, skip_serializing_if = "FileGrantTarget::is_default")]
    pub grant: FileGrantTarget,
}

impl FilePickPermission {
    pub fn diff_key(&self) -> String {
        if self.grant.is_parent() {
            format!("files.pick.{}:parent:{}", self.id, self.access.as_str())
        } else {
            format!("files.pick.{}:{}", self.id, self.access.as_str())
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesPermissions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<FilePickPermission>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub export: bool,
}

impl FilesPermissions {
    pub fn is_empty(&self) -> bool {
        self.picks.is_empty() && !self.export
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthPermissions {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub web_login: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oauth: bool,
}

impl AuthPermissions {
    pub fn is_empty(&self) -> bool {
        !self.web_login && !self.oauth
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagesPermissions {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub palette: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub render: bool,
}

impl ImagesPermissions {
    pub fn is_empty(&self) -> bool {
        !self.palette && !self.render
    }
}

/// Default-deny capability manifest matching `crates/ext-host/src/manifest.rs`.
/// All post-v1 fields carry `#[serde(default, skip_serializing_if = "...")]` so
/// legacy manifests retain their exact serialized JSON fingerprint.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionPermissions {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub library_read: bool,
    #[serde(default)]
    pub metadata_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub library_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collections_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collections_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub achievements_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub achievements_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sessions_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sessions_write: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub downloads_read: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub downloads_control: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_events: bool,
    #[serde(default)]
    pub pre_launch_hook: bool,
    #[serde(default)]
    pub store_adapter: bool,
    #[serde(default)]
    pub ui_slots: Vec<String>,
    #[serde(default)]
    pub kv: bool,
    #[serde(default)]
    pub secrets: bool,
    #[serde(default)]
    pub fs_read_roots: Vec<String>,
    #[serde(default)]
    pub launch_uri_schemes: Vec<String>,
    #[serde(default)]
    pub multi_account: bool,
    /// Optional, mutually approved peers. Each entry binds the other id and major version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<String>,
    /// Granular library read scopes (`games`, `playtime`, `activity`, `art`, `notes`, `paths`, `hidden`, `emulators`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub library_read_scopes: Vec<LibraryReadScope>,
    /// Granular library write scopes (`status`, `categories`, `structure`, `metadata`, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub library_write_scopes: Vec<LibraryWriteScope>,
    /// Granular launch observation, hook, veto, and control permissions.
    #[serde(default, skip_serializing_if = "LaunchPermissions::is_empty")]
    pub launch: LaunchPermissions,
    /// Background scheduler permissions (`every_secs >= 900`, `while_playing`, `playing_secs` in `10..=600`).
    #[serde(default, skip_serializing_if = "BackgroundPermissions::is_empty")]
    pub background: BackgroundPermissions,
    /// Inter-extension data reading, command execution, and topic subscriptions.
    #[serde(default, skip_serializing_if = "PeerExtensionsPermissions::is_empty")]
    pub extensions: PeerExtensionsPermissions,
    /// UI desktop/layout/notification permissions.
    #[serde(default, skip_serializing_if = "UiPermissions::is_empty")]
    pub ui: UiPermissions,
    /// Extended network rate, cookie jar, and LAN/Tailscale local origin permissions.
    #[serde(default, skip_serializing_if = "NetworkPermissions::is_empty")]
    pub network: NetworkPermissions,
    /// Capability-handle file pick and export permissions.
    #[serde(default, skip_serializing_if = "FilesPermissions::is_empty")]
    pub files: FilesPermissions,
    /// Web login and OAuth permissions.
    #[serde(default, skip_serializing_if = "AuthPermissions::is_empty")]
    pub auth: AuthPermissions,
    /// Image palette and composition permissions.
    #[serde(default, skip_serializing_if = "ImagesPermissions::is_empty")]
    pub images: ImagesPermissions,
    /// Anonymous hardware summary permission (`host.system.hardware`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub system_hardware: bool,
    /// Permissions requested on-demand on first use rather than at install time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional_permissions: Vec<String>,
    /// True when the extension declares deep-link URI handling (`irori://ext/<id>/...`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contributes_uri: bool,
    /// Publicly exposed commands invokable by authorized peers via `host.ext.run`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exposed_commands: Vec<String>,
    /// Declarative published data keys (`host.data.*`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<crate::PublishedDataKeySpec>,
    /// Optional expanded extension settings schema (`text`, `secret`, `local_origin`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_schema: Option<Box<crate::ExtensionSettingsSchema>>,
}

impl ExtensionPermissions {
    /// True when the extension has `scope` via either granular scopes or legacy v1 flags.
    pub fn has_library_read(&self, scope: LibraryReadScope) -> bool {
        if self.library_read_scopes.contains(&scope) {
            return true;
        }
        match scope {
            LibraryReadScope::Games | LibraryReadScope::Playtime => self.library_read,
            LibraryReadScope::Activity => self.library_read && self.sessions_read,
            LibraryReadScope::Art
            | LibraryReadScope::Notes
            | LibraryReadScope::Paths
            | LibraryReadScope::Hidden
            | LibraryReadScope::Emulators => false,
        }
    }

    /// True when the extension has any library read capability (legacy or granular).
    pub fn has_any_library_read(&self) -> bool {
        self.library_read || !self.library_read_scopes.is_empty()
    }

    /// True when the extension has `scope` via either granular scopes or legacy v1 flags.
    pub fn has_library_write(&self, scope: LibraryWriteScope) -> bool {
        if self.library_write_scopes.contains(&scope) {
            return true;
        }
        if !self.has_library_read(LibraryReadScope::Games) {
            return false;
        }
        match scope {
            LibraryWriteScope::Favourite | LibraryWriteScope::Rating => self.library_write,
            LibraryWriteScope::Metadata => self.metadata_write,
            LibraryWriteScope::Categories => self.collections_write,
            LibraryWriteScope::Playtime => self.sessions_write,
            LibraryWriteScope::Achievements => self.achievements_write,
            LibraryWriteScope::Status
            | LibraryWriteScope::Structure
            | LibraryWriteScope::Notes
            | LibraryWriteScope::Unlocks
            | LibraryWriteScope::Art
            | LibraryWriteScope::Hidden
            | LibraryWriteScope::CreateLocal
            | LibraryWriteScope::Remove => false,
        }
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
        self.downloads_read && self.has_library_read(LibraryReadScope::Games)
    }

    pub fn can_control_downloads(&self) -> bool {
        self.downloads_control && self.has_library_read(LibraryReadScope::Games)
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

    /// Validate bounds on granular background, network, file-pick, and optional permissions.
    pub fn validate_extended(&self) -> Result<()> {
        if let Some(every) = self.background.every_secs {
            ensure!(
                every >= MIN_BACKGROUND_EVERY_SECS,
                "background.every_secs must be at least {MIN_BACKGROUND_EVERY_SECS} seconds"
            );
        }
        if let Some(playing) = self.background.playing_secs {
            ensure!(
                (MIN_BACKGROUND_PLAYING_SECS..=MAX_BACKGROUND_PLAYING_SECS).contains(&playing),
                "background.playing_secs must be between {MIN_BACKGROUND_PLAYING_SECS} and {MAX_BACKGROUND_PLAYING_SECS} seconds"
            );
        }
        if let Some(rate) = self.network.rate_per_sec {
            ensure!(
                (1..=MAX_NETWORK_RATE_PER_SEC).contains(&rate),
                "network.rate_per_sec must be between 1 and {MAX_NETWORK_RATE_PER_SEC}"
            );
        }
        ensure!(
            self.files.picks.len() <= 16,
            "files.picks must contain at most 16 entries"
        );
        let mut pick_ids = std::collections::BTreeSet::new();
        for pick in &self.files.picks {
            ensure!(
                crate::identifier(&pick.id) && pick_ids.insert(&pick.id),
                "files.picks id must be a unique ASCII identifier"
            );
            ensure!(
                !pick.purpose.trim().is_empty()
                    && pick.purpose.chars().count() <= 160
                    && !pick.purpose.chars().any(char::is_control),
                "files.picks purpose must be 1 to 160 non-control characters"
            );
            if pick.grant.is_parent() {
                ensure!(
                    pick.kind == FilePickKind::File,
                    "files.picks grant='parent' is only valid for kind='file'"
                );
            }
        }
        ensure!(
            self.optional_permissions.len() <= 32,
            "optional_permissions must contain at most 32 entries"
        );
        for key in &self.optional_permissions {
            ensure!(
                !key.is_empty()
                    && key.len() <= 64
                    && key.bytes().all(
                        |b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':')
                    ),
                "invalid optional permission key '{key}'"
            );
        }
        crate::validate_data_specs(&self.data)?;
        if let Some(schema) = &self.settings_schema {
            schema.validate()?;
        }
        ensure!(
            self.exposed_commands.len() <= 32,
            "exposed_commands must contain at most 32 entries"
        );
        for cmd in &self.exposed_commands {
            ensure!(crate::identifier(cmd), "invalid exposed command id '{cmd}'");
        }
        Ok(())
    }
}
