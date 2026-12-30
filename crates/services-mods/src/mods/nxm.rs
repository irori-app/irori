//! Registering Irori as the program that opens `nxm://` links.

use anyhow::{Context as _, Result};

use crate::Svc;

impl Svc<'_> {
    /// Make Irori the program that opens `nxm://` links (the site's "Mod
    /// manager download" button), for this user.
    pub async fn handle_nxm_links(&self) -> Result<()> {
        let cmd =
            irori_core_io::host::external_command().context("Irori's program was not found")?;
        register_nxm(&cmd).await
    }
}

/// Whether Irori can make itself the `nxm://` handler here. macOS reads
/// link handlers from the app bundle only.
pub fn can_handle_nxm_links() -> bool {
    cfg!(any(target_os = "linux", windows)) && !irori_core::paths::is_portable()
}

#[cfg(target_os = "linux")]
async fn register_nxm(cmd: &irori_core_io::host::ExternalCommand) -> Result<()> {
    use irori_core::cmd_spec::CommandSpec;
    use irori_core_io::process::{RunOptions, run};
    use irori_extras::shortcuts::desktop::{NXM_HANDLER_FILE, nxm_handler_entry};

    let apps = irori_core_io::host::host_applications_dir();
    tokio::fs::create_dir_all(&apps).await?;
    let launcher = irori_extras::shortcuts::LauncherCommand::from(cmd.clone());
    let entry = nxm_handler_entry(&launcher);
    irori_core_io::json_store::write_bytes(&apps.join(NXM_HANDLER_FILE), entry.as_bytes())?;
    let spec =
        CommandSpec::new("xdg-mime").args(["default", NXM_HANDLER_FILE, "x-scheme-handler/nxm"]);
    run(&irori_core_io::host::command(spec), RunOptions::default())
        .await?
        .check()
        .map(|_| ())
        .context("the desktop did not accept Irori as the Nexus Mods link handler")
}

#[cfg(any(windows, test))]
pub(super) fn nxm_windows_command(cmd: &irori_core_io::host::ExternalCommand) -> String {
    cmd.to_argv()
        .iter()
        .map(String::as_str)
        .chain(std::iter::once("%1"))
        .map(irori_core::cmd_spec::windows_arg)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
async fn register_nxm(cmd: &irori_core_io::host::ExternalCommand) -> Result<()> {
    use irori_core::cmd_spec::CommandSpec;
    use irori_core_io::process::{RunOptions, run};
    let key = r"HKCU\Software\Classes\nxm";
    let open_key = format!(r"{key}\shell\open\command");
    let command = nxm_windows_command(cmd);
    let steps: [&[&str]; 3] = [
        &["add", key, "/ve", "/d", "URL:Nexus Mods", "/f"],
        &["add", key, "/v", "URL Protocol", "/d", "", "/f"],
        &["add", &open_key, "/ve", "/d", &command, "/f"],
    ];
    for args in steps {
        run(
            &CommandSpec::new("reg").args(args.iter().copied()),
            RunOptions::default(),
        )
        .await?
        .check()
        .context("Windows did not accept Irori as the Nexus Mods link handler")?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
async fn register_nxm(_cmd: &irori_core_io::host::ExternalCommand) -> Result<()> {
    anyhow::bail!("on macOS, Nexus Mods links open only in apps that declare them")
}
