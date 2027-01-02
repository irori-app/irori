//! The `irori-sign-in` helper; see the library for what it does.

use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && let Ok(exe) = std::env::current_exe()
    {
        use std::os::unix::process::CommandExt as _;
        let err = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
            .exec();
        eprintln!("irori-sign-in: continuing without DMA-BUF re-exec: {err}");
    }
    ExitCode::from(irori_sign_in::main(std::env::args().skip(1)))
}
