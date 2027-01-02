#![forbid(unsafe_code)]
//! Boot-sentinel safe-mode
//! recovery, declarative UI slot schema/validation, lazy out-of-process
//! supervision of `irori-ext-host`, mediated host capabilities, OS sandbox
//! drivers, consent/upgrade staging, extension DX CLI handlers, and parent-side
//! `--extension-auth` sign-in execution.

pub mod boot_sentinel;
pub mod catalog_download;
pub mod consent;
pub mod data_bus;
pub mod dev_watch;
pub mod dx;
pub mod event_bus;
pub mod ext_host;
pub mod hooks;
pub mod host_api;
pub mod inventory;
pub mod sandbox;
pub mod shortcuts;
pub mod sign_in;
pub mod ui_slot;
pub mod ui_slot_runner;

pub use boot_sentinel::{BootDecision, BootGuard, BootSentinel};
pub use consent::{
    ConsentStore, DevConsentDecision, DevSessionConsent, ExtensionConsentReport, ExtensionGrant,
    MAX_EXTENSION_BUNDLE_BYTES, MAX_EXTENSION_MANIFEST_BYTES, PermissionDiff, UpgradeOutcome,
    load_extension_dir, sha256_hex,
};
pub use data_bus::{
    DataChangeCallback, DataScope, DataValueType, PublishedDataChange, PublishedDataKeySpec,
    PublishedDataStore, validate_data_specs,
};
pub use dx::{
    EXTENSION_SCHEMA_URL, ExtCliOutput, ExtDiagnostic, ExtDiagnosticSeverity, ExtValidationReport,
    ExtensionKind, handle_ext_build, handle_ext_build_to, handle_ext_check, handle_ext_new,
    irori_d_ts, validate_extension_dir, validate_extension_zip,
};
pub use event_bus::{
    DownloadsEventPayload, EventCause, ExtEvent, ExtensionEventBus, ExtensionScheduler,
    OTHER_EXTENSION_ROUTE, VisibilityCheck,
};
pub use ext_host::{
    CallCancelledError, DEFAULT_IDLE_TTL, DEFAULT_SLOT_ID, ExtHostConfig, ExtHostManager,
    ExtHostSupervisor, ExtensionManifest, ExtensionPermissions, MAX_ACTIVE_WORKERS,
    MAX_CONCURRENT_SPAWNS, MAX_MEDIATED_BODY_BYTES, MediatedFetchError, ReverseRpcContext,
    ReverseRpcFuture, ReverseRpcHandler, UI_ONLY_IDLE_TTL, WorkerKey,
};
pub use hooks::{
    ArtworkSearchRequest, CollectionFilterInput, ExtensionArtworkHit, ExtensionCollectionResult,
    ExtensionMetadataResult, FeedItemRecord, LaunchAfterRequest, LaunchBeforeDecision,
    LaunchBeforeRequest, MetadataResolveRequest,
};
pub use host_api::{
    BrowserOpenHook, ConfinedFsCapability, ConfinedFsPolicy, EmulatorsProvider,
    ExtensionStorageLayout, FileHandleGrant, FileHandleStore, FilePickerHook, FsDirEntry,
    FsReadResult, FsStatResult, HostCapabilities, HttpBroker, KV_PAGE_SIZE, KvStore,
    LaunchConfirmHook, MAX_FS_LIST_ENTRIES, MAX_FS_READ_BYTES, MAX_KV_DB_BYTES,
    MediatedHttpRequest, MediatedHttpResponse, OAuthCallbackHook, OptionalPermissionPrompt,
    SaveAsHook, SecretsStore, SettingsResolver, UiRpcHook, UninstallSummary,
    build_allowlisted_download_client, build_mediated_http_client, mediated_fetch,
    sanitize_error_message, sanitize_extra_filename, validate_allowlisted_download_url,
};
pub use inventory::{
    ExtensionStatus, InstalledExtensionInfo, StagedExtensionCandidate, extract_extension_zip,
    inspect_local_extension, list_installed_extensions,
};
pub use irori_addon_options::{
    AuthPermissions, FileAccess, FileGrantTarget, FilePickKind, FilePickPermission,
    FilesPermissions, ImagesPermissions, LibraryReadScope, LibraryWriteScope, NetworkPermissions,
    TlsPolicy,
};
pub use sandbox::{
    BWRAP_WORKER_MOUNTPOINT, LinuxRootEntry, SandboxOs, SandboxPlan, SandboxProbe,
    SandboxedProcess, build_bwrap_args, build_flatpak_spawn_args, build_windows_sandbox_config,
    plan_worker_sandbox, spawn_hardened_fallback, spawn_sandboxed_worker,
};
pub use sign_in::{
    ExtensionAuthRequest, ExtensionAuthResult, SIGN_IN_EPHEMERAL_SUBDIR, build_extension_auth_args,
    remove_ephemeral_dir_with_retry, resolve_sign_in_binary, run_extension_auth,
    sweep_orphaned_signin_dirs,
};
pub use ui_slot::{
    GamePageSlotPayload, MAX_SLOT_DEPTH, MAX_SLOT_NODES, UiActionOutcome, UiActionPayload,
    UiSlotBar, UiSlotChip, UiSlotKind, UiSlotMetric, UiSlotNode, UiSlotShelfEntry, UiSlotTab,
    validate_action_outcome, validate_action_outcome_with_hosts, validate_https_href,
    validate_slot_tree, validate_slot_tree_with_hosts,
};
pub use ui_slot_runner::{
    GAME_PAGE_SLOT_TIMEOUT_MS, GamePageSlotState, RenderedSlotSection, UI_ACTION_TIMEOUT_MS,
    current_os_name, discover_ui_slot_extensions, fetch_game_page_sections, game_page_slot_payload,
    has_potential_ui_slot_extensions, invoke_game_page_action, invoke_slot_action,
    load_badge_slots, load_bigpicture_shelf_slots, load_sidebar_page_slots, load_slots_for_kind,
};
