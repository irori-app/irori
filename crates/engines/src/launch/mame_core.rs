//! RetroArch's MAME core plays console games only through a `.cmd` file: a
//! command line naming the machine and the cartridge. Opened directly, the
//! core takes a file's name for a machine or a software list entry.

use std::path::Path;

use anyhow::{Context as _, Result, ensure};

use super::GameFile;

/// The machine that plays each console system in MAME.
const MACHINES: &[(&str, &str)] = &[("vsmile", "vsmile")];

/// The file RetroArch opens for `game`: the game itself or, for a console
/// game played with the MAME core, the `.cmd` file written for it in `home`.
/// It keeps the game's name, which RetroArch gives to saves.
pub(super) fn content(
    core: Option<&str>,
    game: &GameFile,
    rom_dir: &Path,
    home: &Path,
) -> Result<String> {
    let machine = MACHINES
        .iter()
        .find(|(system, _)| core == Some("mame") && *system == game.system);
    let rom = game.path.display().to_string();
    let Some((system, machine)) = machine else {
        return Ok(rom);
    };
    ensure!(
        !rom.contains(['"', '\n', '\r']),
        "MAME cannot open a game whose path has quotes or line breaks"
    );
    let dir = home.join("mame-commands").join(system);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut name = game
        .path
        .file_stem()
        .context("the game file has no name")?
        .to_os_string();
    name.push(".cmd");
    let file = dir.join(name);
    // `-rp` adds the games' folder to where the core looks for the BIOS.
    let line = format!("{machine} -rp \"{}\" -cart \"{rom}\"\n", rom_dir.display());
    std::fs::write(&file, line).with_context(|| format!("writing {}", file.display()))?;
    Ok(file.display().to_string())
}
