//! Standalone Linux Wayland gaming session entrypoint (`irori-session`).
//!
//! Invoked by a Display Manager (SDDM, GDM, LightDM, `greetd`) via
//! `/usr/share/wayland-sessions/irori-session.desktop`. Starts a Wayland
//! compositor (`kwin_wayland` without `plasmashell`, `sway`, or `gamescope`)
//! and runs `irori --session` inside it with D-Bus/portal activation, optional
//! Polkit/keyring/PipeWire bootstrap, in-session crash recovery, and clean
//! `systemd --user` environment teardown so subsequent desktop logins remain
//! unaffected.

#[cfg(target_os = "linux")]
mod compositor;
#[cfg(target_os = "linux")]
mod env_d;
#[cfg(target_os = "linux")]
mod guard;

use std::process::ExitCode;

const HELP: &str = "irori-session - standalone Linux Wayland session launcher for Irori

Usage: irori-session [options]

Options:
      --print-compositor   Print the resolved Wayland compositor and exit
      --dry-run            Print the planned compositor launch and exit
      --run-client         Internal: run Irori inside the active compositor
  -V, --version            Print the version
  -h, --help               Print this help

Environment (~/.config/irori/session.conf and ~/.config/environment.d/*.conf are loaded):
  IRORI_SESSION_COMPOSITOR   auto (default), kwin, sway, or gamescope
  IRORI_SESSION_OUTPUT       Preferred DRM output connector (e.g. DP-1, HDMI-A-1)
  IRORI_BIN                  Path to the irori executable (default: irori)
  IRORI_GAMESCOPE_ARGS         Custom gamescope arguments (default: -f --hide-cursor-delay 3000)
  IRORI_GAMESCOPE_INTEGRATION  Set to '1' for opt-in gamescope -e and --mangoapp integration
  VULKAN_ADAPTER               Passed as --prefer-vk-device to gamescope when set
  IRORI_POWER_BUTTON         Set to 'suspend' on handhelds to inhibit power-key shutdown";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("irori-session {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    let print_compositor = args.iter().any(|a| a == "--print-compositor");
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let run_client = args.iter().any(|a| a == "--run-client");

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (print_compositor, dry_run, run_client);
        eprintln!("irori-session: standalone Wayland sessions are only supported on Linux");
        ExitCode::FAILURE
    }

    #[cfg(target_os = "linux")]
    linux::run(print_compositor, dry_run, run_client, &args)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use compositor::{
        Compositor, GamescopeLaunchOptions, compositor_env, find_in_path, gamescope_args,
        gamescope_integration_enabled, resolve_compositor,
    };
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::OpenOptionsExt as _;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    /// Well-known Polkit authentication agent paths across major Linux distros.
    const POLKIT_AGENTS: &[&str] = &[
        "/usr/libexec/kf6/polkit-kde-authentication-agent-1",
        "/usr/lib/polkit-kde-authentication-agent-1",
        "/usr/lib/x86_64-linux-gnu/libexec/polkit-kde-authentication-agent-1",
        "/usr/lib/aarch64-linux-gnu/libexec/polkit-kde-authentication-agent-1",
        "/usr/libexec/polkit-gnome-authentication-agent-1",
        "/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1",
        "/usr/lib/policykit-1-gnome/polkit-gnome-authentication-agent-1",
        "/usr/libexec/polkit-mate-authentication-agent-1",
        "/usr/lib/mate-polkit/polkit-mate-authentication-agent-1",
        "/usr/bin/lxpolkit",
    ];

    /// Environment variables cleared from `systemd --user` when the session
    /// finishes so a subsequent GNOME or Plasma login starts with a clean bus.
    const UNSET_ON_EXIT: &[&str] = &[
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "XAUTHORITY",
        "XDG_CURRENT_DESKTOP",
    ];

    struct TempFileGuard(PathBuf);

    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    struct ClientSessionGuard {
        helpers: Vec<Child>,
        path_env: String,
        home_dir: Option<PathBuf>,
    }

    impl Drop for ClientSessionGuard {
        fn drop(&mut self) {
            shutdown_steam_cleanly(self.home_dir.as_deref(), &self.path_env);
            for child in &mut self.helpers {
                let _ = child.kill();
                let _ = child.wait();
            }
            if let Some(systemctl) = find_in_path("systemctl", &self.path_env) {
                let _ = Command::new(systemctl)
                    .args(["--user", "unset-environment"])
                    .args(UNSET_ON_EXIT)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

    /// Parse Steam's PID from `~/.steam/steam.pid` or Flatpak Steam's pid file,
    /// returning `(pid, is_flatpak)`.
    pub(super) fn read_steam_pid(home: &Path) -> Option<(u32, bool)> {
        let candidates = [
            (home.join(".steam/steam.pid"), false),
            (
                home.join(".var/app/com.valvesoftware.Steam/.steam/steam.pid"),
                true,
            ),
        ];
        for (path, is_flatpak) in candidates {
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(pid) = raw.trim().parse::<u32>()
                && pid > 1
            {
                return Some((pid, is_flatpak));
            }
        }
        None
    }

    fn process_is_steam(pid: u32) -> bool {
        let Ok(comm) = fs::read_to_string(format!("/proc/{pid}/comm")) else {
            return false;
        };
        let name = comm.trim();
        name == "steam" || name == "steamwebhelper"
    }

    /// Ask a background Steam client started during the session to exit cleanly
    /// via `steam -shutdown` (or Flatpak equivalent, capped at 4s) so the
    /// compositor returns directly to GDM/SDDM instead of dropping into Steam
    /// Big Picture.
    fn shutdown_steam_cleanly(home: Option<&Path>, path_env: &str) {
        let Some(home) = home else {
            return;
        };
        let Some((pid, is_flatpak)) = read_steam_pid(home) else {
            return;
        };
        if !process_is_steam(pid) {
            return;
        }
        let mut shutdown_child = if !is_flatpak && let Some(steam) = find_in_path("steam", path_env)
        {
            Command::new(steam)
                .arg("-shutdown")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        } else if is_flatpak && let Some(flatpak) = find_in_path("flatpak", path_env) {
            Command::new(flatpak)
                .args(["run", "com.valvesoftware.Steam", "-shutdown"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        } else {
            None
        };
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if !process_is_steam(pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Some(ref mut child) = shutdown_child {
            if let Err(err) = child.kill() {
                eprintln!("irori-session: stopping Steam shutdown helper failed: {err}");
            }
            if let Err(err) = child.wait() {
                eprintln!("irori-session: waiting for Steam shutdown helper failed: {err}");
            }
        }
        if process_is_steam(pid) {
            if is_flatpak && let Some(flatpak) = find_in_path("flatpak", path_env) {
                if let Err(err) = Command::new(flatpak)
                    .args(["kill", "com.valvesoftware.Steam"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                {
                    eprintln!("irori-session: flatpak kill Steam failed: {err}");
                }
            } else if let Some(kill_bin) = find_in_path("kill", path_env)
                && let Err(err) = Command::new(kill_bin)
                    .args(["-TERM", &pid.to_string()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
            {
                eprintln!("irori-session: SIGTERM Steam pid {pid} failed: {err}");
            }
        }
    }

    pub(super) fn run(
        print_compositor: bool,
        dry_run: bool,
        run_client: bool,
        raw_args: &[String],
    ) -> ExitCode {
        let mut env = collect_session_env();
        let path_env = env.get("PATH").cloned().unwrap_or_default();

        if run_client {
            return run_inside_compositor(&env, &path_env);
        }

        let (comp, comp_bin) = match resolve_compositor(
            env.get("IRORI_SESSION_COMPOSITOR").map(String::as_str),
            |bin| find_in_path(bin, &path_env),
        ) {
            Ok(found) => found,
            Err(msg) => {
                eprintln!("irori-session: {msg}");
                return ExitCode::FAILURE;
            }
        };

        if print_compositor {
            println!("{} ({})", comp.name(), comp_bin.display());
            return ExitCode::SUCCESS;
        }

        for (k, v) in compositor_env(comp) {
            env.insert(k, v);
        }

        let self_exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("irori-session: cannot resolve own executable path: {e}");
                return ExitCode::FAILURE;
            }
        };

        if dry_run {
            print_plan(comp, &comp_bin, &self_exe, &env);
            return ExitCode::SUCCESS;
        }

        // Ensure a D-Bus session bus exists before launching the compositor.
        if env
            .get("DBUS_SESSION_BUS_ADDRESS")
            .is_none_or(|v| v.trim().is_empty())
            && let Some(dbus_run) = find_in_path("dbus-run-session", &path_env)
        {
            let status = Command::new(dbus_run)
                .arg("--")
                .arg(&self_exe)
                .args(raw_args)
                .envs(&env)
                .status();
            return exit_code_from(status);
        }

        let tracker = runtime_dir(&env).join("irori-session.starts");
        if guard::check_and_record_outer(&tracker, guard::now_secs()) {
            eprintln!(
                "irori-session: detected {} rapid session failures within {}s; aborting to avoid a display-manager login loop",
                guard::MAX_OUTER_FAILURES,
                guard::OUTER_WINDOW_SECS
            );
            std::thread::sleep(Duration::from_secs(2));
            return ExitCode::FAILURE;
        }

        let started = Instant::now();
        let status = launch_compositor(comp, &comp_bin, &self_exe, &env);
        if started.elapsed().as_secs() >= guard::HEALTHY_SESSION_SECS
            || status.as_ref().is_ok_and(|s| s.success())
        {
            guard::clear_outer(&tracker);
        }
        exit_code_from(status)
    }

    fn collect_session_env() -> BTreeMap<String, String> {
        let mut env: BTreeMap<String, String> = std::env::vars().collect();
        if let Some(config_dir) = xdg_config_home(&env) {
            load_config_overrides(&config_dir, &mut env);
        }
        env
    }

    pub(super) fn load_config_overrides(config_dir: &Path, env: &mut BTreeMap<String, String>) {
        // Load Irori's managed session.conf first so manual environment.d/*.conf
        // overrides still take precedence.
        let session_conf = env_d::load_file(&config_dir.join("irori").join("session.conf"), env);
        env.extend(session_conf);
        let overrides = env_d::load_dir(&config_dir.join("environment.d"), env);
        env.extend(overrides);
    }

    fn xdg_config_home(env: &BTreeMap<String, String>) -> Option<PathBuf> {
        if let Some(dir) = env.get("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
            return Some(PathBuf::from(dir));
        }
        env.get("HOME")
            .filter(|s| !s.is_empty())
            .map(|home| PathBuf::from(home).join(".config"))
    }

    fn runtime_dir(env: &BTreeMap<String, String>) -> PathBuf {
        if let Some(dir) = env.get("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()) {
            return PathBuf::from(dir);
        }
        let cache = env
            .get("XDG_CACHE_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env.get("HOME")
                    .filter(|s| !s.is_empty())
                    .map(|home| PathBuf::from(home).join(".cache"))
            });
        if let Some(dir) = cache.map(|c| c.join("irori"))
            && fs::create_dir_all(&dir).is_ok()
        {
            return dir;
        }
        std::env::temp_dir()
    }

    fn print_plan(
        comp: Compositor,
        comp_bin: &Path,
        self_exe: &Path,
        env: &BTreeMap<String, String>,
    ) {
        println!("compositor={}", comp.name());
        println!("binary={}", comp_bin.display());
        println!("XDG_SESSION_TYPE=wayland");
        println!("XDG_CURRENT_DESKTOP={}", comp.xdg_current_desktop());
        match comp {
            Compositor::Kwin => {
                let client = format!(
                    "{} --run-client",
                    compositor::shell_quote(&self_exe.to_string_lossy())
                );
                println!(
                    "command={} --xwayland --exit-with-session {}",
                    comp_bin.display(),
                    client
                );
            }
            Compositor::Sway => {
                println!("command={} -c <temp-sway-conf>", comp_bin.display());
            }
            Compositor::Gamescope => {
                let path_env = env.get("PATH").map(String::as_str).unwrap_or_default();
                let integration_mode = gamescope_integration_enabled(env);
                let has_mangoapp = integration_mode && find_in_path("mangoapp", path_env).is_some();
                let args = gamescope_args(GamescopeLaunchOptions {
                    user_args: env.get("IRORI_GAMESCOPE_ARGS").map(String::as_str),
                    vulkan_adapter: env.get("VULKAN_ADAPTER").map(String::as_str),
                    preferred_output: env.get("IRORI_SESSION_OUTPUT").map(String::as_str),
                    supports_hide_cursor_delay: probe_gamescope_hide_cursor_delay(comp_bin),
                    integration_mode,
                    has_mangoapp,
                });
                println!(
                    "command={} {} -- {} --run-client",
                    comp_bin.display(),
                    args.join(" "),
                    self_exe.display()
                );
            }
        }
    }

    fn launch_compositor(
        comp: Compositor,
        comp_bin: &Path,
        self_exe: &Path,
        env: &BTreeMap<String, String>,
    ) -> std::io::Result<std::process::ExitStatus> {
        match comp {
            Compositor::Kwin => {
                let client = format!(
                    "{} --run-client",
                    compositor::shell_quote(&self_exe.to_string_lossy())
                );
                Command::new(comp_bin)
                    .args(["--xwayland", "--exit-with-session", &client])
                    .envs(env)
                    .status()
            }
            Compositor::Sway => {
                let conf_path = runtime_dir(env).join(format!(
                    "irori-sway-{}-{}.conf",
                    std::process::id(),
                    guard::now_secs()
                ));
                let config_text = compositor::sway_config(
                    self_exe,
                    compositor::suspend_on_power_key(env),
                    env.get("IRORI_SESSION_OUTPUT").map(String::as_str),
                );
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&conf_path)?;
                std::io::Write::write_all(&mut file, config_text.as_bytes())?;
                drop(file);
                let _guard = TempFileGuard(conf_path.clone());
                Command::new(comp_bin)
                    .arg("-c")
                    .arg(&conf_path)
                    .envs(env)
                    .status()
            }
            Compositor::Gamescope => {
                let path_env = env.get("PATH").map(String::as_str).unwrap_or_default();
                let integration_mode = gamescope_integration_enabled(env);
                let has_mangoapp = integration_mode && find_in_path("mangoapp", path_env).is_some();
                let args = gamescope_args(GamescopeLaunchOptions {
                    user_args: env.get("IRORI_GAMESCOPE_ARGS").map(String::as_str),
                    vulkan_adapter: env.get("VULKAN_ADAPTER").map(String::as_str),
                    preferred_output: env.get("IRORI_SESSION_OUTPUT").map(String::as_str),
                    supports_hide_cursor_delay: probe_gamescope_hide_cursor_delay(comp_bin),
                    integration_mode,
                    has_mangoapp,
                });
                let mut child_env = env.clone();
                let mut _mango_guard = None;
                if has_mangoapp
                    && child_env
                        .get("MANGOAPP_CONFIGFILE")
                        .is_none_or(|v| v.trim().is_empty())
                {
                    let mango_path = runtime_dir(env).join(format!(
                        "irori-mangoapp-{}-{}.conf",
                        std::process::id(),
                        guard::now_secs()
                    ));
                    let mut file = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(0o600)
                        .open(&mango_path)?;
                    std::io::Write::write_all(&mut file, b"no_display\n")?;
                    drop(file);
                    child_env.insert(
                        "MANGOAPP_CONFIGFILE".into(),
                        mango_path.to_string_lossy().into_owned(),
                    );
                    _mango_guard = Some(TempFileGuard(mango_path));
                }
                Command::new(comp_bin)
                    .args(&args)
                    .arg("--")
                    .arg(self_exe)
                    .arg("--run-client")
                    .envs(&child_env)
                    .status()
            }
        }
    }

    fn probe_gamescope_hide_cursor_delay(gamescope_bin: &Path) -> bool {
        Command::new(gamescope_bin)
            .arg("--help")
            .stdin(Stdio::null())
            .output()
            .ok()
            .is_some_and(|out| {
                String::from_utf8_lossy(&out.stdout).contains("--hide-cursor-delay")
                    || String::from_utf8_lossy(&out.stderr).contains("--hide-cursor-delay")
            })
    }

    fn run_inside_compositor(env: &BTreeMap<String, String>, path_env: &str) -> ExitCode {
        update_activation_environment(env, path_env);
        start_pipewire_best_effort(path_env);

        let mut session_guard = ClientSessionGuard {
            helpers: Vec::new(),
            path_env: path_env.to_string(),
            home_dir: env.get("HOME").filter(|s| !s.is_empty()).map(PathBuf::from),
        };

        let is_kde = env
            .get("XDG_CURRENT_DESKTOP")
            .is_some_and(|v| v.split(':').any(|d| d.eq_ignore_ascii_case("kde")));
        if is_kde
            && let Some(output) = env
                .get("IRORI_SESSION_OUTPUT")
                .map(|s| s.trim())
                .filter(|s| compositor::valid_output_connector(s))
        {
            apply_kwin_primary_output_best_effort(output, env, path_env);
        }
        if !is_kde {
            start_gnome_keyring_secrets(env, path_env);
        }
        if let Some(agent) = spawn_polkit_agent(env) {
            session_guard.helpers.push(agent);
        }
        if compositor::suspend_on_power_key(env)
            && let Some(inhibit) = spawn_power_key_inhibitor(path_env)
        {
            session_guard.helpers.push(inhibit);
        }
        start_ibus_best_effort(env, path_env);

        let irori_bin = env
            .get("IRORI_BIN")
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| find_in_path("irori", path_env))
            .unwrap_or_else(|| PathBuf::from("irori"));

        let mut supervisor = guard::ClientSupervisor::default();
        loop {
            let started = Instant::now();
            let status = Command::new(&irori_bin).arg("--session").envs(env).status();
            let exit_code = match status {
                Ok(s) => s.code(),
                Err(e) => {
                    eprintln!(
                        "irori-session: failed to start {}: {e}",
                        irori_bin.display()
                    );
                    return ExitCode::FAILURE;
                }
            };
            match supervisor.on_exit(exit_code, started.elapsed()) {
                guard::ClientAction::ExitClean => return ExitCode::SUCCESS,
                guard::ClientAction::Restart => {
                    eprintln!(
                        "irori-session: irori exited unexpectedly ({exit_code:?}); restarting inside session"
                    );
                    std::thread::sleep(Duration::from_millis(500));
                }
                guard::ClientAction::AbortCrashLoop => {
                    eprintln!(
                        "irori-session: irori crashed {} times within {}s; ending session",
                        guard::MAX_FAST_CLIENT_CRASHES,
                        guard::HEALTHY_SESSION_SECS
                    );
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    fn update_activation_environment(env: &BTreeMap<String, String>, path_env: &str) {
        let Some(tool) = find_in_path("dbus-update-activation-environment", path_env) else {
            return;
        };
        // Deliberately omit IRORI_SESSION so systemd --user never leaks
        // standalone-session state into a subsequent desktop login.
        let vars = [
            "WAYLAND_DISPLAY",
            "DISPLAY",
            "XDG_CURRENT_DESKTOP",
            "XDG_SESSION_TYPE",
        ];
        let ok = Command::new(&tool)
            .arg("--systemd")
            .args(vars)
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            let _ = Command::new(tool)
                .args(vars)
                .envs(env)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    fn start_pipewire_best_effort(path_env: &str) {
        if let Some(systemctl) = find_in_path("systemctl", path_env) {
            let _ = Command::new(systemctl)
                .args([
                    "--user",
                    "start",
                    "pipewire",
                    "pipewire-pulse",
                    "wireplumber",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    fn apply_kwin_primary_output_best_effort(
        output: &str,
        env: &BTreeMap<String, String>,
        path_env: &str,
    ) {
        if let Some(kscreen) = find_in_path("kscreen-doctor", path_env)
            && let Err(err) = Command::new(kscreen)
                .arg(format!("output.{output}.primary"))
                .envs(env)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        {
            eprintln!("irori-session: kscreen-doctor failed: {err}");
        }
    }

    fn start_gnome_keyring_secrets(env: &BTreeMap<String, String>, path_env: &str) {
        if let Some(daemon) = find_in_path("gnome-keyring-daemon", path_env)
            && let Err(err) = Command::new(daemon)
                .args(["--start", "--components=secrets"])
                .envs(env)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        {
            eprintln!("irori-session: gnome-keyring-daemon failed: {err}");
        }
    }

    fn spawn_polkit_agent(env: &BTreeMap<String, String>) -> Option<Child> {
        for path in POLKIT_AGENTS {
            if Path::new(path).is_file()
                && let Ok(child) = Command::new(path)
                    .envs(env)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            {
                return Some(child);
            }
        }
        None
    }

    fn spawn_power_key_inhibitor(path_env: &str) -> Option<Child> {
        let inhibit = find_in_path("systemd-inhibit", path_env)?;
        Command::new(inhibit)
            .args([
                "--what=handle-power-key",
                "--who=irori-session",
                "--why=Irori session handles power button suspend",
                "sleep",
                "infinity",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    }

    fn start_ibus_best_effort(env: &BTreeMap<String, String>, path_env: &str) {
        if let Some(ibus) = find_in_path("ibus-daemon", path_env)
            && let Err(err) = Command::new(ibus)
                .args(["-d", "-r", "--panel=disable", "--emoji-extension=disable"])
                .envs(env)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        {
            eprintln!("irori-session: ibus-daemon failed: {err}");
        }
    }

    fn exit_code_from(status: std::io::Result<std::process::ExitStatus>) -> ExitCode {
        match status {
            Ok(s) if s.success() => ExitCode::SUCCESS,
            Ok(s) => ExitCode::from(s.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(1)),
            Err(e) => {
                eprintln!("irori-session: {e}");
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_mentions_supported_flags_and_env() {
        assert!(HELP.contains("--print-compositor"));
        assert!(HELP.contains("--dry-run"));
        assert!(HELP.contains("IRORI_SESSION_COMPOSITOR"));
        assert!(HELP.contains("IRORI_SESSION_OUTPUT"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "unit test cleanup in zero-dependency crate without irori-core"
    )]
    fn session_conf_loads_before_environment_d_and_reads_steam_pid() {
        let dir =
            std::env::temp_dir().join(format!("irori-session-main-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("irori")).unwrap();
        std::fs::create_dir_all(dir.join("environment.d")).unwrap();
        std::fs::write(
            dir.join("irori/session.conf"),
            "IRORI_SESSION_OUTPUT=DP-1\nIRORI_SESSION_COMPOSITOR=gamescope\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("environment.d/10-user.conf"),
            "IRORI_SESSION_COMPOSITOR=sway\n",
        )
        .unwrap();

        let mut env = std::collections::BTreeMap::new();
        linux::load_config_overrides(&dir, &mut env);
        assert_eq!(
            env.get("IRORI_SESSION_OUTPUT").map(String::as_str),
            Some("DP-1")
        );
        assert_eq!(
            env.get("IRORI_SESSION_COMPOSITOR").map(String::as_str),
            Some("sway"),
            "environment.d must keep precedence over session.conf"
        );

        std::fs::create_dir_all(dir.join(".steam")).unwrap();
        std::fs::write(dir.join(".steam/steam.pid"), "4242\n").unwrap();
        assert_eq!(linux::read_steam_pid(&dir), Some((4242, false)));

        let flatpak_dir = dir.join("fp");
        std::fs::create_dir_all(flatpak_dir.join(".var/app/com.valvesoftware.Steam/.steam"))
            .unwrap();
        std::fs::write(
            flatpak_dir.join(".var/app/com.valvesoftware.Steam/.steam/steam.pid"),
            "5150\n",
        )
        .unwrap();
        assert_eq!(linux::read_steam_pid(&flatpak_dir), Some((5150, true)));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
