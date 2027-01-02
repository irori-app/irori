//! Cross-platform configuration, validation, password generation, secret
//! storage, environment filtering, and helper argument parsing for the
//! Windows game sandbox.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use irori_core::{
    GameId, Paths,
    cmd_spec::{CommandSpec, is_secret_var},
};
use serde::{Deserialize, Serialize};

/// CLI flag that invokes Irori as the elevated Windows sandbox helper.
pub const HELPER_FLAG: &str = "--sandbox-helper";

/// Restricted non-administrator Windows local account name.
pub const SANDBOX_USERNAME: &str = "irori-sandbox";

/// Required prefix for single-instance named pipes carrying setup passwords.
pub const PIPE_PREFIX: &str = r"\\.\pipe\irori-sandbox-";

/// Required prefix for legacy `netsh` Windows Firewall rules managed by the sandbox.
pub const FIREWALL_RULE_PREFIX: &str = "IroriSandbox-";

/// Maximum number of paths accepted by a single `grant` helper call.
const MAX_GRANT_PATHS: usize = 8;

/// Maximum number of legacy firewall rules accepted by a single helper call.
pub(super) const MAX_TEARDOWN_RULES: usize = 64;

/// Strictly typed commands accepted by `irori --sandbox-helper`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperAction {
    /// Create or reset `irori-sandbox` with a password read from `pipe`, and
    /// hide it from the Windows sign-in screen.
    Provision { pipe: String },
    /// Grant scoped Modify ACLs to `irori-sandbox` on each validated folder.
    Grant { paths: Vec<PathBuf> },
    /// Install SID-scoped WFP block filters for `irori-sandbox` across all 4
    /// ALE layers, and remove any legacy `IroriSandbox-*` netsh rules.
    FirewallBlock {
        persistent: bool,
        legacy_rules: Vec<String>,
    },
    /// Remove Irori's SID-scoped WFP filters and any legacy `IroriSandbox-*`
    /// netsh rules.
    FirewallClear { legacy_rules: Vec<String> },
    /// Install per-executable WFP block filters (`FWPM_CONDITION_ALE_APP_ID`)
    /// across all 4 ALE layers for a game running as the normal Windows user.
    FirewallAppBlock { persistent: bool, exe: PathBuf },
    /// Remove per-executable WFP block filters for the listed executables (or
    /// all Irori app-scoped WFP filters when `exes` is empty).
    FirewallAppClear { exes: Vec<PathBuf> },
    /// Remove the `irori-sandbox` account, sign-in registry entry, WFP
    /// filters, and any legacy `IroriSandbox-*` netsh rules.
    Teardown { rules: Vec<String> },
}

/// Credentials persisted through `irori-secrets` (`<config>/windows-sandbox.json`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxCredentials {
    pub username: String,
    pub password: String,
}

impl fmt::Debug for SandboxCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SandboxCredentials")
            .field("username", &self.username)
            .field("password", &"***")
            .finish()
    }
}

impl Drop for SandboxCredentials {
    fn drop(&mut self) {
        zeroize_string(&mut self.password);
    }
}

/// Overwrite sensitive byte buffers in memory without dead-store elimination.
pub(super) fn zeroize_bytes(buf: &mut [u8]) {
    for slot in buf.iter_mut() {
        // SAFETY: `slot` is a valid, aligned, exclusively borrowed mutable reference.
        #[expect(unsafe_code, reason = "volatile zeroize of in-memory secret bytes")]
        unsafe {
            std::ptr::write_volatile(slot, 0)
        };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Overwrite sensitive UTF-8 string storage in memory without dead-store elimination.
pub(super) fn zeroize_string(s: &mut String) {
    // SAFETY: writing ASCII NUL bytes (`0x00`) preserves valid UTF-8.
    #[expect(unsafe_code, reason = "volatile zeroize of in-memory secret bytes")]
    let bytes = unsafe { s.as_bytes_mut() };
    zeroize_bytes(bytes);
    s.clear();
}

/// Where encrypted sandbox credentials live (`<config>/windows-sandbox.json`).
pub fn credentials_path() -> PathBuf {
    Paths::get().config.join("windows-sandbox.json")
}

/// Generate a cryptographically random 32-byte-entropy password that satisfies
/// Windows local account complexity policies without quotes or whitespace.
pub fn generate_password() -> String {
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const DIGIT: &[u8] = b"23456789";
    const SYMBOL: &[u8] = b"!@#$%^&*-_+=";

    let primary = irori_secrets::random_bytes_32();
    let extra = irori_secrets::random_bytes_32();
    let mut password = URL_SAFE_NO_PAD.encode(primary);
    password.push(UPPER[usize::from(extra[0]) % UPPER.len()] as char);
    password.push(LOWER[usize::from(extra[1]) % LOWER.len()] as char);
    password.push(DIGIT[usize::from(extra[2]) % DIGIT.len()] as char);
    password.push(SYMBOL[usize::from(extra[3]) % SYMBOL.len()] as char);
    password
}

/// Store sandbox credentials using `irori-secrets` (AES-256-GCM + OS keyring).
pub fn save_credentials_at(path: &Path, password: &str) -> Result<()> {
    let creds = SandboxCredentials {
        username: SANDBOX_USERNAME.to_string(),
        password: password.to_string(),
    };
    irori_secrets::write_json(path, &creds).context("Could not save Windows sandbox credentials")
}

/// Load sandbox credentials from `irori-secrets`.
pub fn load_credentials_at(path: &Path) -> Result<Option<SandboxCredentials>> {
    irori_secrets::read_json(path).context("Could not read Windows sandbox credentials")
}

/// Remove stored sandbox credentials from disk.
pub fn remove_credentials_at(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(anyhow::Error::from(e))
            .with_context(|| format!("Could not remove {}", path.display())),
    }
}

/// Validate a named pipe path handed to `--sandbox-helper provision`.
pub fn valid_pipe_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix(PIPE_PREFIX) else {
        return false;
    };
    !suffix.is_empty()
        && suffix.len() <= 80
        && suffix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Validate a legacy Windows Firewall rule name so the helper can only touch
/// rules created by earlier Irori sandbox releases.
pub fn valid_firewall_rule(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix(FIREWALL_RULE_PREFIX) else {
        return false;
    };
    !suffix.is_empty()
        && suffix.len() <= 120
        && suffix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Deterministic legacy Windows Firewall rule name scoped to `id`.
pub fn firewall_rule_name(id: &GameId) -> String {
    let runner = id.runner.id();
    let app: String = id
        .app_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let app = if app.is_empty() { "game" } else { app.as_str() };
    format!("{FIREWALL_RULE_PREFIX}{runner}-{app}")
}

fn has_unsafe_path_chars(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.is_empty()
        || text
            .chars()
            .any(|c| c == '"' || c == '\0' || c.is_control())
}

fn resolve_for_guard(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
        if let Ok(mut canon) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                canon.push(part);
            }
            return canon;
        }
    }
    path.to_path_buf()
}

/// Validate a directory target before granting `irori-sandbox` Modify ACLs.
/// Resolves symlinks and junctions before calling
/// [`irori_core_io::fs_guard::check_deletable`] so system folders, drive roots,
/// `$HOME`, direct children of `$HOME`, and Irori's own config/data roots can
/// never be opened to the sandbox user.
pub fn validate_grant_path(
    path: &Path,
    home: Option<&Path>,
    protected: &[PathBuf],
) -> Result<PathBuf> {
    if has_unsafe_path_chars(path) {
        bail!("Refusing to grant sandbox access to an invalid path");
    }
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        bail!(
            "Refusing to grant sandbox access to {}: path must be absolute without '..'",
            path.display()
        );
    }
    let resolved = resolve_for_guard(path);
    if has_unsafe_path_chars(&resolved) {
        bail!("Refusing to grant sandbox access to an invalid path");
    }
    let home = home.map(resolve_for_guard);
    let protected: Vec<PathBuf> = protected.iter().map(|p| resolve_for_guard(p)).collect();
    irori_core_io::fs_guard::check_deletable(&resolved, home.as_deref(), &protected)
        .with_context(|| format!("Refusing to grant sandbox access to {}", path.display()))?;
    Ok(resolved)
}

/// Validate an executable path before passing it to WFP app-block or legacy
/// firewall helpers.
pub fn validate_firewall_exe(path: &Path) -> Result<PathBuf> {
    if has_unsafe_path_chars(path) {
        bail!("Invalid executable path for sandbox firewall rule");
    }
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        bail!(
            "Sandbox firewall target {} must be an absolute path without '..'",
            path.display()
        );
    }
    let has_name = path
        .file_name()
        .is_some_and(|n| !n.is_empty() && n != "." && n != "..");
    if !has_name {
        bail!(
            "Sandbox firewall target {} has no file name",
            path.display()
        );
    }
    Ok(path.to_path_buf())
}

/// Resolve and validate the target executable path of `spec` for per-app WFP
/// network blocking (`noNetwork = true`, `noHome = false`).
pub fn resolve_app_firewall_exe(spec: &CommandSpec) -> Result<PathBuf> {
    let raw = Path::new(&spec.program);
    let candidate = if raw.is_absolute() {
        raw.to_path_buf()
    } else if let Some(cwd) = spec.cwd.as_deref()
        && cwd.is_absolute()
    {
        cwd.join(raw)
    } else {
        raw.to_path_buf()
    };
    let validated = validate_firewall_exe(&candidate)?;
    let resolved = std::fs::canonicalize(&validated).unwrap_or(validated);
    let clean = PathBuf::from(strip_verbatim_prefix(&resolved));
    validate_firewall_exe(&clean)
}

/// Return `Some(sandbox_home)` only when home isolation (`noHome`) is enabled.
pub fn sandbox_home_for_env(
    settings: irori_settings_schema::SandboxSettings,
    sandbox_home: &Path,
) -> Option<&Path> {
    settings.no_home.then_some(sandbox_home)
}

fn validate_legacy_rules(raw: &[String]) -> Result<Vec<String>> {
    if raw.len() > MAX_TEARDOWN_RULES {
        bail!("too many legacy firewall rules");
    }
    let mut rules = Vec::with_capacity(raw.len());
    for rule in raw {
        if !valid_firewall_rule(rule) {
            bail!("invalid firewall rule name");
        }
        rules.push(rule.clone());
    }
    Ok(rules)
}

/// Parse and strictly validate CLI arguments passed to `--sandbox-helper`.
/// Passwords are never accepted in CLI arguments.
pub fn parse_helper_args(
    args: &[String],
    home: Option<&Path>,
    protected: &[PathBuf],
) -> Result<HelperAction> {
    let Some((cmd, rest)) = args.split_first() else {
        bail!("missing sandbox helper subcommand");
    };
    match cmd.as_str() {
        "provision" => {
            if rest.len() != 1 || !valid_pipe_name(&rest[0]) {
                bail!("invalid provision arguments");
            }
            Ok(HelperAction::Provision {
                pipe: rest[0].clone(),
            })
        }
        "grant" => {
            if rest.is_empty() || rest.len() > MAX_GRANT_PATHS {
                bail!("invalid grant path count");
            }
            let mut paths = Vec::with_capacity(rest.len());
            for raw in rest {
                paths.push(validate_grant_path(Path::new(raw), home, protected)?);
            }
            Ok(HelperAction::Grant { paths })
        }
        "firewall-block" => {
            let Some((mode_arg, legacy)) = rest.split_first() else {
                bail!("invalid firewall-block arguments");
            };
            let persistent = match mode_arg.as_str() {
                "persistent" => true,
                "temporary" => false,
                _ => bail!("invalid firewall-block mode"),
            };
            let legacy_rules = validate_legacy_rules(legacy)?;
            Ok(HelperAction::FirewallBlock {
                persistent,
                legacy_rules,
            })
        }
        "firewall-clear" => {
            let legacy_rules = validate_legacy_rules(rest)?;
            Ok(HelperAction::FirewallClear { legacy_rules })
        }
        "firewall-app-block" => {
            if rest.len() != 2 {
                bail!("invalid firewall-app-block arguments");
            }
            let persistent = match rest[0].as_str() {
                "persistent" => true,
                "temporary" => false,
                _ => bail!("invalid firewall-app-block mode"),
            };
            let exe = validate_firewall_exe(Path::new(&rest[1]))?;
            Ok(HelperAction::FirewallAppBlock { persistent, exe })
        }
        "firewall-app-clear" => {
            if rest.len() > MAX_TEARDOWN_RULES {
                bail!("too many firewall-app-clear executables");
            }
            let mut exes = Vec::with_capacity(rest.len());
            for raw in rest {
                exes.push(validate_firewall_exe(Path::new(raw))?);
            }
            Ok(HelperAction::FirewallAppClear { exes })
        }
        "teardown" => {
            let rules = validate_legacy_rules(rest)?;
            Ok(HelperAction::Teardown { rules })
        }
        _ => bail!("unknown sandbox helper subcommand"),
    }
}

/// Safe Windows host environment variables kept when spawning a sandboxed game.
const SAFE_HOST_ENV: &[&str] = &[
    "ALLUSERSPROFILE",
    "COMMONPROGRAMFILES",
    "COMMONPROGRAMFILES(X86)",
    "COMMONPROGRAMW6432",
    "COMPUTERNAME",
    "COMSPEC",
    "DRIVERDATA",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATH",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "PROCESSOR_LEVEL",
    "PROCESSOR_REVISION",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "PUBLIC",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "WINDIR",
];

/// Safe graphics, runtime, and controller variable prefixes kept from the host.
const SAFE_HOST_PREFIXES: &[&str] = &[
    "AMD_", "DXVK_", "MESA_", "NV_", "SDL_", "VK_", "VKD3D_", "__GL_", "__NV_",
];

/// Strip a Windows verbatim prefix (`\\?\`) when present so redirected
/// profile environment variables and WFP file-name lookups stay compatible
/// with legacy CRT/Win32 callers.
pub(crate) fn strip_verbatim_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
}

/// Extract Windows `(HOMEDRIVE, HOMEPATH)` from a drive-rooted path such as
/// `C:\Users\...` (or `\\?\C:\Users\...`). Returns `None` for non-drive paths.
pub(crate) fn windows_drive_and_path(path: &Path) -> Option<(String, String)> {
    let clean = strip_verbatim_prefix(path);
    let bytes = clean.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
        && let Some((drive, rest)) = clean.split_at_checked(2)
    {
        return Some((drive.to_ascii_uppercase(), rest.replace('/', r"\")));
    }
    None
}

/// Build the filtered environment map for a Windows sandboxed process.
pub fn sandbox_env(
    host_vars: impl IntoIterator<Item = (String, String)>,
    launch_env: &BTreeMap<String, String>,
    env_remove: &[String],
    sandbox_home: Option<&Path>,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for (k, v) in host_vars {
        let upper = k.to_ascii_uppercase();
        if is_secret_var(&k) {
            continue;
        }
        let allowed = SAFE_HOST_ENV.contains(&upper.as_str())
            || SAFE_HOST_PREFIXES.iter().any(|p| upper.starts_with(p));
        if allowed {
            env.insert(k, v);
        }
    }
    for (k, v) in launch_env {
        env.retain(|existing, _| !existing.eq_ignore_ascii_case(k));
        env.insert(k.clone(), v.clone());
    }
    for removed in env_remove {
        env.retain(|existing, _| !existing.eq_ignore_ascii_case(removed));
    }
    env.insert("IRORI_SANDBOX".into(), "1".into());
    if let Some(home) = sandbox_home {
        let home_str = strip_verbatim_prefix(home);
        let home_clean = Path::new(&home_str);
        let roaming = home_clean.join("AppData").join("Roaming");
        let local = home_clean.join("AppData").join("Local");
        let temp = home_clean.join("Temp");
        let computer_name = env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("COMPUTERNAME"))
            .map(|(_, v)| v.clone());
        let mut overrides = vec![
            ("USERPROFILE", home_str.clone()),
            ("HOME", home_str),
            ("APPDATA", roaming.to_string_lossy().into_owned()),
            ("LOCALAPPDATA", local.to_string_lossy().into_owned()),
            ("TEMP", temp.to_string_lossy().into_owned()),
            ("TMP", temp.to_string_lossy().into_owned()),
            ("USERNAME", SANDBOX_USERNAME.to_string()),
        ];
        if let Some(domain) = computer_name {
            overrides.push(("USERDOMAIN", domain));
        }
        if let Some((drive, home_path)) = windows_drive_and_path(home) {
            overrides.push(("HOMEDRIVE", drive));
            overrides.push(("HOMEPATH", home_path));
        }
        for (k, v) in overrides {
            env.retain(|existing, _| !existing.eq_ignore_ascii_case(k));
            env.insert(k.into(), v);
        }
    }
    env
}

/// Format a [`CommandSpec`] into a Win32 command line for `CreateProcessWithLogonW`.
pub fn windows_command_line(spec: &CommandSpec) -> String {
    let mut parts = Vec::with_capacity(1 + spec.args.len() + spec.raw_args.len());
    let program = spec.program.to_string_lossy();
    parts.push(irori_core::cmd_spec::windows_arg(&program));
    for arg in spec.expanded_args() {
        let s = arg.to_string_lossy();
        if s.is_empty() || s.contains([' ', '\t', '"']) {
            parts.push(irori_core::cmd_spec::windows_arg(&s));
        } else {
            parts.push(s.into_owned());
        }
    }
    for raw in &spec.raw_args {
        parts.push(raw.to_string_lossy().into_owned());
    }
    parts.join(" ")
}

/// Encode an environment map as a Win32 Unicode environment block
/// (`KEY=VALUE\0...\0\0`), sorted case-insensitively as required by Win32.
pub fn encode_environment_block(env: &BTreeMap<String, String>) -> Vec<u16> {
    let mut entries: Vec<(&String, &String)> = env.iter().collect();
    irori_core::util::sort_by_key(&mut entries, |(a, _)| a.to_ascii_uppercase());
    let mut block = Vec::new();
    for (k, v) in entries {
        if k.is_empty() || k.contains('=') || k.contains('\0') || v.contains('\0') {
            continue;
        }
        block.extend(k.encode_utf16());
        block.push(u16::from(b'='));
        block.extend(v.encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}
