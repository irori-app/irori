"""Keep the Nix package in step with the programs and files Irori uses."""
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parent.parent
NIX_DIR = ROOT / "nix"
UNWRAPPED = NIX_DIR / "irori-unwrapped.nix"

# Programs `nix/irori-unwrapped.nix` puts on PATH, by the package providing them.
NIX_PATH = {
    "aria2c": "aria2",
    "aurelia": "aurelia",
    "bsdtar": "libarchive",
    "bwrap": "bubblewrap",
    "ffmpeg": "ffmpeg",
    "fuse-overlayfs": "fuse-overlayfs",
    "grim": "grim",
    "innoextract": "innoextract",
    "lspci": "pciutils",
    "ludusavi": "ludusavi",
    "pactl": "pulseaudio",
    "umu-run": "umu-launcher",
    "unzip": "unzip",
    "update-desktop-database": "desktop-file-utils",
    "vulkaninfo": "vulkan-tools",
    "xdg-mime": "xdg-utils",
    "xdg-open": "xdg-utils",
    "yt-dlp": "yt-dlp",
}
# Every Linux system has these; setuid fusermount must come from the host.
HOST_BASE = {"env", "fusermount", "fusermount3", "kill", "ps", "sh", "tar", "true"}
# Optional tools and compositor/DE CLIs Irori detects and offers or skips, or Irori itself.
USER_INSTALLED = {
    "flatpak",
    "flatpak-spawn",
    "gamemoderun",
    "gamescope",
    "hyprctl",
    "irori",
    "kscreen-doctor",
    "mangohud",
    "mangoapp",  # Optional MangoHud companion used with Gamescope.
    "snap",
    "steam",
    "sunshine",
    "swaymsg",
    "unrar",
    "wine",
    "wineserver",
    "winetricks",
    "wtype",
    "ytm-rs",
}
# Windows and macOS system programs.
OTHER_OS = {
    "cmd",
    "cmd.exe",
    "open",
    "osascript",
    "powershell.exe",
    "reg",
    "reg.exe",
    "regedit.exe",
    "rundll32.exe",
    "taskkill.exe",
}

LOOKUP = re.compile(
    r"\b(?:find_program|find_preferred_program|which::which|which|CommandSpec::new|Command::new)"
    r"\(\s*&?\[?\s*((?:\"[A-Za-z0-9._+-]+\"\s*,?\s*)+)"
)
INLINE_TESTS = re.compile(r"#\[cfg\(test\)\]\s*mod\s+\w+\s*\{.*", re.S)


def production_sources():
    for path in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        rel = path.relative_to(ROOT).as_posix()
        if path.name == "tests.rs" or path.name.endswith("_tests.rs") or "/tests/" in rel:
            continue
        yield rel, path.read_text(encoding="utf-8")


def looked_up_programs():
    found = {}
    for rel, text in production_sources():
        for args in LOOKUP.findall(INLINE_TESTS.sub("", text)):
            for name in re.findall(r"\"([^\"]+)\"", args):
                found.setdefault(name, rel)
    return found


def nix_path_packages():
    text = UNWRAPPED.read_text(encoding="utf-8")
    block = text.split("--prefix PATH", 1)[1].split("''", 1)[0]
    return set(re.findall(r"^\s*([a-z0-9][a-z0-9-]*)\b(?=\s*(?:#|$))", block, re.M))


class NixPackagingTests(unittest.TestCase):
    def test_every_looked_up_program_is_classified(self):
        classes = [set(NIX_PATH), HOST_BASE, USER_INSTALLED, OTHER_OS]
        found = looked_up_programs()
        for name, rel in sorted(found.items()):
            owners = sum(name in c for c in classes)
            self.assertEqual(
                owners,
                1,
                f"{rel} runs `{name}`: add it to `nix/irori-unwrapped.nix` PATH and NIX_PATH here, "
                "or to HOST_BASE, USER_INSTALLED or OTHER_OS (see .agents/skills/irori-packaging/SKILL.md)",
            )
        stale = sorted(set().union(*classes) - set(found))
        self.assertEqual(stale, [], "classified programs no longer looked up anywhere; drop them here")

    def test_nix_path_provides_every_program_it_claims(self):
        packages = nix_path_packages()
        for program, package in sorted(NIX_PATH.items()):
            self.assertIn(package, packages, f"`{program}` needs `{package}` in the irori wrapper's PATH")

    def test_files_the_nix_build_installs_exist(self):
        for nix in sorted(NIX_DIR.glob("*.nix")):
            text = nix.read_text(encoding="utf-8")
            for rel in sorted(set(re.findall(r"\bpackaging/[A-Za-z0-9._/-]+", text))):
                self.assertTrue((ROOT / rel).exists(), f"{nix.name} uses missing {rel}")

    def test_unwrapped_supports_optional_bnet_gamelogin_helper(self):
        text = UNWRAPPED.read_text(encoding="utf-8")
        self.assertIn("bnetGamelogin ? null", text)
        self.assertIn("$out/libexec/irori/irori-bnet-gamelogin.exe", text)
        self.assertIn("$app/Contents/Resources/irori-bnet-gamelogin.exe", text)

    def test_flake_builds_the_bnet_gamelogin_helper(self):
        flake = (ROOT / "flake.nix").read_text(encoding="utf-8")
        self.assertRegex(flake, r"bnetGamelogin\s*=")
        self.assertIn("./nix/bnet-gamelogin.nix", flake)
        self.assertTrue((NIX_DIR / "bnet-gamelogin.nix").is_file())

    def test_unwrapped_decouples_macos_plist_and_release_workflow(self):
        text = UNWRAPPED.read_text(encoding="utf-8")
        self.assertIn("from macos_plist import macos_info", text)
        self.assertNotIn("from package import macos_info", text)
        self.assertIn("includeReleaseWorkflow ? false", text)
        self.assertIn('CARGO_PROFILE_RELEASE_LTO = "thin";', text)
        self.assertIn('CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";', text)
        flake = (ROOT / "flake.nix").read_text(encoding="utf-8")
        self.assertIn("includeReleaseWorkflow = true", flake)
        self.assertTrue((ROOT / "packaging" / "macos_plist.py").is_file())


if __name__ == "__main__":
    unittest.main()
