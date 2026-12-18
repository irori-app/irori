//! Expanded runtime dependency catalog, friendly component names, native
//! Linux shared-library extraction, and official Windows redistributable links
//! used by [`super::analysis`].

use super::distro::Family;

/// A missing Windows runtime dependency detected in a game log or PE header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingDep {
    /// Human-readable component name (e.g. `"Visual C++ 2022"`).
    pub label: &'static str,
    /// The DLL or message that triggered this dependency (e.g. `"msvcp140.dll"`).
    pub trigger: String,
    /// The winetricks/protontricks verb that installs it.
    pub verb: &'static str,
    /// Whether `winetricks.log` already records this verb in the prefix.
    pub already_installed: bool,
}

/// Official Microsoft Visual C++ 2015-2022 redistributable installer (Windows).
pub const WINDOWS_VCREDIST_URL: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
/// Official Microsoft DirectX End-User Runtime installer (Windows).
pub const WINDOWS_DIRECTX_URL: &str = "https://www.microsoft.com/en-us/download/details.aspx?id=35";

/// Windows libraries games often lack, with the winetricks verb that
/// installs them. Names are matched as case-insensitive prefixes of the DLL
/// file name. Longer prefixes appear before shorter ones.
pub(crate) const RUNTIME_VERBS: &[(&str, &str)] = &[
    // Visual C++ 2015-2022 + UCRT
    ("vcruntime140", "vcrun2022"),
    ("msvcp140", "vcrun2022"),
    ("concrt140", "vcrun2022"),
    ("vcomp140", "vcrun2022"),
    ("mfc140", "vcrun2022"),
    ("atl140", "vcrun2022"),
    ("ucrtbase", "vcrun2022"),
    ("api-ms-win-crt-", "vcrun2022"),
    // Older Visual C++ runtimes
    ("msvcp120", "vcrun2013"),
    ("msvcr120", "vcrun2013"),
    ("msvcp110", "vcrun2012"),
    ("msvcr110", "vcrun2012"),
    ("msvcp100", "vcrun2010"),
    ("msvcr100", "vcrun2010"),
    ("msvcp90", "vcrun2008"),
    ("msvcr90", "vcrun2008"),
    ("msvcp80", "vcrun2005"),
    ("msvcr80", "vcrun2005"),
    ("mfc42", "mfc42"),
    // DirectX helper & shader compiler libraries
    ("d3dx9_", "d3dx9"),
    ("d3dx10_", "d3dx10"),
    ("d3dx11_", "d3dx11_43"),
    ("d3dcompiler_43", "d3dcompiler_43"),
    ("d3dcompiler_47", "d3dcompiler_47"),
    ("d3dcsx_43", "d3dcompiler_43"),
    // Input, audio, physics & media foundation
    ("xinput1_", "xinput"),
    ("xaudio2_", "xact"),
    ("x3daudio", "xact"),
    ("xapofx", "xact"),
    ("openal32", "openal"),
    ("physxloader", "physx"),
    ("physxcore", "physx"),
    ("mfplat", "mf"),
    ("mfreadwrite", "mf"),
    ("evr.dll", "mf"),
    ("quartz", "quartz"),
    // .NET & WebView2
    ("mscoree", "dotnet48"),
    ("hostfxr", "dotnetdesktop8"),
    ("coreclr", "dotnetdesktop8"),
    ("webview2loader", "webview2"),
    // Fonts / GDI+
    ("gdiplus", "corefonts"),
];

/// Verbs that also put the Visual C++ 2015-2022 runtime (`*140.dll`) in a
/// prefix.
pub(crate) const VCRUN_140: &[&str] = &["vcrun2015", "vcrun2017", "vcrun2019", "vcrun2022"];

/// Human-friendly display name for a winetricks/protontricks verb.
pub fn verb_display_name(verb: &str) -> &'static str {
    match verb {
        "vcrun2022" | "vcrun2019" | "vcrun2017" | "vcrun2015" => "Visual C++ 2022",
        "vcrun2013" => "Visual C++ 2013",
        "vcrun2012" => "Visual C++ 2012",
        "vcrun2010" => "Visual C++ 2010",
        "vcrun2008" => "Visual C++ 2008",
        "vcrun2005" => "Visual C++ 2005",
        "mfc42" => "Visual C++ 6 MFC (mfc42)",
        "d3dx9" => "DirectX 9 (d3dx9)",
        "d3dx10" => "DirectX 10 (d3dx10)",
        "d3dx11_43" => "DirectX 11 (d3dx11)",
        "d3dcompiler_43" => "DirectX Shader Compiler 43",
        "d3dcompiler_47" => "DirectX Shader Compiler 47",
        "xinput" => "XInput",
        "xact" => "XAudio / XACT",
        "openal" => "OpenAL",
        "physx" => "NVIDIA PhysX",
        "mf" => "Media Foundation",
        "quartz" => "DirectShow (Quartz)",
        "dotnet48" | "dotnet481" => ".NET Framework 4.8",
        "dotnetdesktop8" => ".NET 8 Desktop Runtime",
        "dotnetdesktop6" => ".NET 6 Desktop Runtime",
        "webview2" => "Edge WebView2",
        "corefonts" => "Windows Core Fonts",
        _ => "Windows Runtime",
    }
}

/// Official Windows redistributable URL for a missing DLL when running natively
/// on Windows (no Wine prefix involved).
pub fn windows_redist_for_dll(dll: &str) -> Option<(&'static str, &'static str)> {
    let verb = verb_for_dll(dll)?;
    match verb {
        "vcrun2022" | "vcrun2013" | "vcrun2012" | "vcrun2010" => {
            Some(("Visual C++ Redistributable", WINDOWS_VCREDIST_URL))
        }
        "d3dx9" | "d3dx10" | "d3dx11_43" | "d3dcompiler_43" | "d3dcompiler_47" | "xinput"
        | "xact" => Some(("DirectX End-User Runtime", WINDOWS_DIRECTX_URL)),
        _ => None,
    }
}

/// The winetricks verb that installs `dll` (a file name, any case).
pub fn verb_for_dll(dll: &str) -> Option<&'static str> {
    let lower = dll.to_ascii_lowercase();
    RUNTIME_VERBS
        .iter()
        .find(|(name, _)| lower.starts_with(name))
        .map(|(_, verb)| *verb)
}

/// Extract missing native Linux shared libraries from loader error lines such
/// as `error while loading shared libraries: libopenal.so.1: cannot open...`.
pub fn missing_native_libs<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    const MARKER: &str = "error while loading shared libraries:";
    let mut libs = Vec::new();
    for line in lines {
        let lower = line.to_ascii_lowercase();
        let Some(pos) = lower.find(MARKER) else {
            continue;
        };
        let Some(rest) = line.get(pos + MARKER.len()..) else {
            continue;
        };
        let rest = rest.trim_start();
        let lib = rest.split([':', ' ', '\t']).next().unwrap_or("").trim();
        if lib.contains(".so") && !libs.iter().any(|l: &String| l.eq_ignore_ascii_case(lib)) {
            libs.push(lib.to_string());
        }
    }
    libs
}

/// Distro install command for `protontricks` when a Steam game needs prefix
/// verbs and `protontricks` is not installed.
pub(super) fn protontricks_command(family: Family) -> String {
    match family {
        Family::Arch => "sudo pacman -S --needed protontricks".into(),
        Family::Debian | Family::Ubuntu => "sudo apt install protontricks".into(),
        Family::Fedora => "sudo dnf install protontricks".into(),
        Family::Suse => "sudo zypper install protontricks".into(),
    }
}

/// Distro install command for well-known missing native `.so` libraries.
pub(super) fn native_lib_command(family: Family, libs: &[String]) -> Option<String> {
    let mut pkgs: Vec<&'static str> = Vec::new();
    let mut add = |p: &'static str| {
        if !pkgs.contains(&p) {
            pkgs.push(p);
        }
    };
    for lib in libs {
        let l = lib.to_ascii_lowercase();
        if l.starts_with("libopenal.so") {
            match family {
                Family::Arch => add("openal"),
                Family::Debian | Family::Ubuntu => add("libopenal1"),
                Family::Fedora => add("openal-soft"),
                Family::Suse => add("libopenal1"),
            }
        } else if l.starts_with("libsdl2") {
            match family {
                Family::Arch => add("sdl2"),
                Family::Debian | Family::Ubuntu => add("libsdl2-2.0-0"),
                Family::Fedora => add("SDL2"),
                Family::Suse => add("libSDL2-2_0-0"),
            }
        } else if l.starts_with("libglu.so") {
            match family {
                Family::Arch => add("glu"),
                Family::Debian | Family::Ubuntu => add("libglu1-mesa"),
                Family::Fedora => add("mesa-libGLU"),
                Family::Suse => add("libGLU1"),
            }
        } else if l.starts_with("libvulkan.so") {
            match family {
                Family::Arch => add("vulkan-icd-loader"),
                Family::Debian | Family::Ubuntu => add("libvulkan1"),
                Family::Fedora => add("vulkan-loader"),
                Family::Suse => add("libvulkan1"),
            }
        } else if l.starts_with("libcurl") {
            match family {
                Family::Arch => add("curl"),
                Family::Debian | Family::Ubuntu => add("libcurl4"),
                Family::Fedora => add("libcurl"),
                Family::Suse => add("libcurl4"),
            }
        }
    }
    if pkgs.is_empty() {
        return None;
    }
    let list = pkgs.join(" ");
    Some(match family {
        Family::Arch => format!("sudo pacman -S --needed {list}"),
        Family::Debian | Family::Ubuntu => format!("sudo apt install {list}"),
        Family::Fedora => format!("sudo dnf install {list}"),
        Family::Suse => format!("sudo zypper install {list}"),
    })
}
