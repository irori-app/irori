//! Extract a small allowlist from the official nested archives. Never invoke
//! the upstream root installer or write to Vulkan/systemd search directories.
use anyhow::{Context, Result, bail, ensure};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{fs, io::Read, os::unix::fs::PermissionsExt, path::Path};
use xz2::read::XzDecoder;

pub(super) const YAML_URL: &str =
    "https://deb.debian.org/debian/pool/main/y/yaml-cpp/libyaml-cpp0.8_0.8.0+dfsg-7_amd64.deb";
pub(super) const YAML_HASH: &str =
    "120ef7f4d076f3307d374133154e34106817be874323e8bc2814130d3dccbb8a";

pub(super) fn verify(data: &[u8], digest: &str) -> Result<()> {
    ensure!(hex::encode(Sha256::digest(data)) == digest, "SHA-256");
    Ok(())
}
fn member(input: impl Read, name: &str, max: u64) -> Result<Vec<u8>> {
    for e in tar::Archive::new(input.take(256 << 20)).entries()? {
        let mut e = e?;
        if e.path()?.strip_prefix(".").unwrap_or(&e.path()?) != Path::new(name) {
            continue;
        }
        ensure!(
            e.header().entry_type().is_file() && e.size() <= max,
            "invalid package member: {name}"
        );
        let mut data = Vec::new();
        e.read_to_end(&mut data)?;
        return Ok(data);
    }
    bail!("missing package member: {name}")
}
fn deb_data(mut ar: &[u8]) -> Result<&[u8]> {
    ar = ar.strip_prefix(b"!<arch>\n").context("deb")?;
    while ar.len() >= 60 {
        let len = std::str::from_utf8(&ar[48..58])?.trim().parse::<usize>()?;
        ensure!(len <= ar.len() - 60, "deb length");
        if ar.starts_with(b"data.tar.xz ") {
            return Ok(&ar[60..60 + len]);
        }
        ar = ar.get(60 + len + len % 2..).context("deb padding")?;
    }
    bail!("data.tar.xz")
}
fn elf(data: &[u8], bits: u8) -> Result<()> {
    ensure!(
        data.len() > 64
            && data.starts_with(b"\x7fELF")
            && data[4] == bits
            && data[5] == 1
            && data[18..20] == [if bits == 2 { 62 } else { 3 }, 0],
        "ELF architecture"
    );
    Ok(())
}

pub(super) fn stage(archive: &[u8], yaml: &[u8], dir: &Path) -> Result<()> {
    verify(yaml, YAML_HASH)?;
    let deb = deb_data(yaml)?;
    let dep = member(
        XzDecoder::new(deb),
        "usr/lib/x86_64-linux-gnu/libyaml-cpp.so.0.8.0",
        4 << 20,
    )?;
    elf(&dep, 2)?;
    fs::write(dir.join("libyaml-cpp.so.0.8"), dep)?;
    fs::write(
        dir.join("yaml-cpp.copyright"),
        member(
            XzDecoder::new(deb),
            "usr/share/doc/libyaml-cpp0.8/copyright",
            1 << 20,
        )?,
    )?;
    let pkg = member(
        GzDecoder::new(archive),
        "MangoHud/MangoHud-package.tar",
        192 << 20,
    )?;
    let server = member(&pkg[..], "usr/bin/mangohud-server", 96 << 20)?;
    elf(&server, 2)?;
    let exe = dir.join("mangohud-server");
    fs::write(&exe, server)?;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    for (lib, arch, bits) in [("lib64", "x86_64", 2), ("lib32", "x86", 1)] {
        let path = format!("usr/lib/mangohud/{lib}/libMangoHud-next.so");
        let layer = member(&pkg[..], &path, 48 << 20)?;
        elf(&layer, bits)?;
        let dest = dir.join(format!("layer-{arch}.so"));
        fs::write(&dest, layer)?;
        let name = format!("MangoHud-next.{arch}.json");
        let manifest = member(
            &pkg[..],
            &format!("usr/share/vulkan/implicit_layer.d/{name}"),
            64 << 10,
        )?;
        let mut doc: serde_json::Value = serde_json::from_slice(&manifest)?;
        ensure!(
            doc["layer"]["enable_environment"]["MANGOHUD_NEXT"] == "1",
            "Vulkan manifest"
        );
        doc["layer"]["library_path"] = serde_json::to_value(dest)?;
        fs::write(dir.join(name), serde_json::to_vec(&doc)?)?;
    }
    Ok(())
}

// The address is private to this test. Never replace the session bus for a
// real game, since it may rely on desktop portals, Steam or accessibility.
const PROBE: &str = r#"
set -eu
LD_LIBRARY_PATH="$1" "$1/mangohud-server" --stop-on-idle &
server=$!
trap 'kill "$server" 2>/dev/null || true; wait "$server" || true' EXIT
for i in 1 2 3 4 5 6 7 8 9 10; do
    if busctl --user --timeout=1 call io.mangohud.socket /io/mangohud/socket io.mangohud.socket1 get_metrics >/dev/null 2>&1; then
        if [ "$2" != probe ]; then
            dir=$1
            mode=$2
            set -- --width "$3" --height 400
            if [ "$mode" = test ]; then set -- "$@" --c 300; fi
            if [ "$mode" = interactive ]; then
                printf '%s' "$DBUS_SESSION_BUS_ADDRESS" >"$dir/bus"
                if [ -n "${DISPLAY:-}" ]; then set -- "$@" --wsi xcb; fi
                VK_ADD_IMPLICIT_LAYER_PATH="$dir" MANGOHUD_NEXT=1 DISABLE_MANGOHUD=1 /bin/sh -c 'echo $$ >"$XDG_CONFIG_HOME/cube.pid"; exec vkcube "$@"' cube "$@"
            else
                VK_ADD_IMPLICIT_LAYER_PATH="$dir" MANGOHUD_NEXT=1 DISABLE_MANGOHUD=1 vkcube "$@"
            fi
        fi
        exit 0
    fi
    sleep 0.2
done
exit 1
"#;
pub(super) fn probe(dir: &Path, profile: Option<&str>) -> Result<()> {
    let config = dir.join("MangoHud");
    fs::create_dir_all(&config)?;
    if let Some(yml) = profile {
        fs::write(config.join("MangoHud.yml"), yml)?;
    }
    let output = probe_command(dir, if profile.is_some() { "test" } else { "probe" }).output()?;
    ensure!(
        output.status.success(),
        "MangoHud Next: {}",
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(300)
            .collect::<String>()
    );
    Ok(())
}
// A narrow diagnostic window clips horizontal profiles even before the
// first edit. Size it from the same table the server is about to display.
fn test_width(dir: &Path, mode: &str) -> u32 {
    if mode != "interactive" {
        return 640;
    }
    let Some(config) = fs::read(dir.join("MangoHud/MangoHud.yml"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return 640;
    };
    let cols = config["windows"][0]["table"]["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row.as_array())
        .map(|cells| cells.len())
        .max()
        .unwrap_or(0);
    let font = config["options"]["font_size"].as_u64().unwrap_or(16) as u32;
    (cols as u32 * (font * 5 + 12))
        .max(640)
        .min(super::display_size().0.saturating_sub(48).max(320))
}
fn probe_command(dir: &Path, mode: &str) -> std::process::Command {
    use std::process::Command;
    let mut cmd = if mode == "interactive" {
        Command::new("/usr/bin/dbus-run-session")
    } else {
        let mut cmd = Command::new("/usr/bin/timeout");
        cmd.args([
            "--kill-after=2",
            if mode == "test" { "45" } else { "8" },
            "/usr/bin/dbus-run-session",
        ]);
        cmd
    };
    cmd.args(["--", "/bin/sh", "-c", PROBE, "irori-next"])
        .arg(dir)
        .arg(mode)
        .arg(test_width(dir, mode).to_string())
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_CONFIG_HOME", dir)
        .env_remove("DISABLE_MANGOHUD_NEXT");
    cmd
}

// Only the private test session belongs to this process group.
pub(super) fn interactive(dir: &Path, updates: super::Updates) -> Result<()> {
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;
    use std::os::unix::process::CommandExt;
    use std::sync::mpsc::RecvTimeoutError;
    let mut controls = super::cube::Controls::default();
    let mut child = probe_command(dir, "interactive").process_group(0).spawn()?;
    let result = loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "MangoHud Next: {status}");
            return Ok(());
        }
        if controls.pressed(dir) {
            super::cube::toggle(dir);
        }
        match updates.recv_timeout(std::time::Duration::from_millis(50)) {
            Ok(super::CubeCommand::Toggle) => super::cube::toggle(dir),
            Ok(super::CubeCommand::Profile(data, shortcut)) => {
                controls.bind(shortcut);
                let config = dir.join("MangoHud");
                if let Err(e) =
                    super::commit(&config, &config.join("MangoHud.yml"), data.as_bytes())
                {
                    break Err(e);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    let group = Pid::from_raw(child.id() as i32);
    if let Err(e) = killpg(group, Signal::SIGTERM)
        && e != nix::errno::Errno::ESRCH
    {
        return Err(e.into());
    }
    child.wait()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_payloads_are_rejected() {
        assert!(verify(b"bad", YAML_HASH).is_err());
        assert!(deb_data(b"!<arch>\ncorrupt").is_err());
        assert!(elf(&[0; 80], 2).is_err());
        assert!(member(&b"truncated"[..], "file", 4096).is_err());
    }
    #[test]
    #[ignore = "requires verified release fixtures and a private session bus"]
    fn release_server() {
        let root = std::path::PathBuf::from(std::env::var_os("IRORI_NEXT_FIXTURES").unwrap());
        let archive = fs::read(root.join("rc2.tar.gz")).unwrap();
        verify(
            &archive,
            "84824b820fcc7d286abb1423e56a13724dd2edf07b874c1845d13ba30c1bd3b5",
        )
        .unwrap();
        let tmp = tempfile::tempdir_in(root.clone()).unwrap();
        stage(
            &archive,
            &fs::read(root.join("yaml.deb")).unwrap(),
            tmp.path(),
        )
        .unwrap();
        probe(tmp.path(), None).unwrap();
    }
}
