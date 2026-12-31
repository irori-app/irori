//! PadForge is a separate, already-running application. Do not launch it or request elevation.
use super::{Change, Snapshot, padforge};
use anyhow::{Result, ensure};
use std::os::windows::io::AsRawHandle;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, LocalFree},
    Security::{
        Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT},
        IsWellKnownSid, OWNER_SECURITY_INFORMATION, WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
    Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT},
};

fn verify(pipe: &NamedPipeClient) -> Result<()> {
    let mut owner = std::ptr::null_mut();
    let mut descriptor = std::ptr::null_mut();
    let none = std::ptr::null_mut();
    // SAFETY: the borrowed handle lives through this call, and the returned SID
    // belongs to the descriptor freed once after both checks.
    #[expect(unsafe_code, reason = "Win32 named pipe owner verification")]
    let trusted = unsafe {
        let rc = GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            none,
            none.cast(),
            none.cast(),
            &mut descriptor,
        );
        ensure!(rc == ERROR_SUCCESS, "unverified PadForge endpoint");
        let ok = !owner.is_null()
            && (IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(owner, WinLocalSystemSid) != 0);
        LocalFree(descriptor);
        ok
    };
    ensure!(trusted, "unexpected PadForge owner");
    Ok(())
}
async fn request(command: &str) -> Result<String> {
    let mut pipe = ClientOptions::new()
        .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
        .open(r"\\.\pipe\PadForge.Control")?;
    verify(&pipe)?;
    pipe.write_all(format!("{command}\n").as_bytes()).await?;
    let mut line = String::new();
    BufReader::new(pipe.take(65537))
        .read_line(&mut line)
        .await?;
    ensure!(
        line.len() <= 65536 && line.ends_with('\n'),
        "invalid PadForge response"
    );
    Ok(line.trim_end().to_owned())
}
pub(super) async fn inspect(link: &str, _: &str, _: &str) -> Result<Change> {
    let initial = padforge::prepare(&request("state").await?, link)?;
    ensure!(
        request("query")
            .await?
            .eq_ignore_ascii_case("ok default unpinned"),
        super::Occupied
    );
    Ok(initial)
}
pub(super) async fn read(expected: &Snapshot) -> Result<Snapshot> {
    padforge::state(&request("state").await?, &expected.device)
}
pub(super) async fn set(from: &Snapshot, state: &Snapshot) -> Result<()> {
    ensure!(read(from).await? == *from, super::Occupied);
    let reply = request(&padforge::command(state)?).await?;
    if matches!(
        reply.as_str(),
        "error not-allowed" | "error unknown-profile" | "error bad-argument"
    ) {
        return Err(super::Rejected.into());
    }
    ensure!(reply.starts_with("ok "), "unconfirmed PadForge change");
    Ok(())
}
