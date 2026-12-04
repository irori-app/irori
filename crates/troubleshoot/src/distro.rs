//! Linux distribution family detection and GPU Vulkan driver install hints.

/// Graphics vendors a Vulkan driver is chosen for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    Amd,
    Intel,
    Nvidia,
}

impl GpuVendor {
    /// The vendor of a PCI vendor id (`1002`, `8086`, `10de`).
    pub fn from_pci(id: &str) -> Option<Self> {
        match id
            .trim()
            .trim_start_matches("0x")
            .to_ascii_lowercase()
            .as_str()
        {
            "1002" => Some(Self::Amd),
            "8086" => Some(Self::Intel),
            "10de" => Some(Self::Nvidia),
            _ => None,
        }
    }
}

/// The distribution families whose package names are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    Arch,
    Debian,
    Ubuntu,
    Fedora,
    Suse,
}

/// An os-release document's `ID` and `ID_LIKE`, lower case, `ID` first.
pub fn distro_ids(os_release: &str) -> Vec<String> {
    let value = |key: &str| {
        os_release.lines().find_map(|l| {
            let v = l.trim().strip_prefix(key)?.strip_prefix('=')?;
            Some(v.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
        })
    };
    let mut ids: Vec<String> = Vec::new();
    for v in [value("ID"), value("ID_LIKE")].into_iter().flatten() {
        for id in v.split_whitespace() {
            if !ids.iter().any(|i| i == id) {
                ids.push(id.to_string());
            }
        }
    }
    ids
}

pub(crate) fn family(ids: &[String]) -> Option<Family> {
    // Image-based systems (SteamOS, Bazzite, Silverblue) ship their drivers
    // and install packages differently, so no command is offered there.
    const IMAGE_BASED: &[&str] = &["steamos", "bazzite", "silverblue", "kinoite", "nixos"];
    if ids.iter().any(|i| IMAGE_BASED.contains(&i.as_str())) {
        return None;
    }
    ids.iter().find_map(|id| match id.as_str() {
        "arch" | "manjaro" | "endeavouros" | "cachyos" | "garuda" => Some(Family::Arch),
        "ubuntu" | "pop" | "linuxmint" | "elementary" | "zorin" => Some(Family::Ubuntu),
        "debian" => Some(Family::Debian),
        "fedora" | "nobara" | "ultramarine" => Some(Family::Fedora),
        "suse" | "opensuse" | "opensuse-tumbleweed" | "opensuse-leap" => Some(Family::Suse),
        _ => None,
    })
}

/// The command that installs the 64- and 32-bit Vulkan drivers for `vendors`
/// on the distribution `ids` names ([`distro_ids`]); `None` when the
/// distribution or a GPU isn't one whose packages are known. Irori shows it
/// to copy and never runs it.
pub fn vulkan_driver_command(ids: &[String], vendors: &[GpuVendor]) -> Option<String> {
    let family = family(ids)?;
    if vendors.is_empty() {
        return None;
    }
    let mut packages: Vec<&str> = Vec::new();
    let mut add = |names: &[&'static str]| {
        for n in names {
            if !packages.contains(n) {
                packages.push(n);
            }
        }
    };
    for vendor in vendors {
        match (family, vendor) {
            (Family::Arch, GpuVendor::Amd) => add(&["vulkan-radeon", "lib32-vulkan-radeon"]),
            (Family::Arch, GpuVendor::Intel) => add(&["vulkan-intel", "lib32-vulkan-intel"]),
            (Family::Arch, GpuVendor::Nvidia) => add(&["nvidia-utils", "lib32-nvidia-utils"]),
            (Family::Debian | Family::Ubuntu, GpuVendor::Amd | GpuVendor::Intel) => {
                add(&["mesa-vulkan-drivers", "mesa-vulkan-drivers:i386"])
            }
            // Ubuntu picks the NVIDIA driver itself; Debian's carries its
            // Vulkan driver in a package of its own.
            (Family::Ubuntu, GpuVendor::Nvidia) => {
                return Some("sudo ubuntu-drivers install".into());
            }
            (Family::Debian, GpuVendor::Nvidia) => add(&["nvidia-driver", "nvidia-vulkan-icd"]),
            (Family::Fedora, GpuVendor::Amd | GpuVendor::Intel) => {
                add(&["mesa-vulkan-drivers", "mesa-vulkan-drivers.i686"])
            }
            // From RPM Fusion, which Fedora's NVIDIA driver comes from.
            (Family::Fedora, GpuVendor::Nvidia) => {
                add(&["akmod-nvidia", "xorg-x11-drv-nvidia-libs.i686"])
            }
            (Family::Suse, GpuVendor::Amd) => add(&["libvulkan_radeon", "libvulkan_radeon-32bit"]),
            (Family::Suse, GpuVendor::Intel) => add(&["libvulkan_intel", "libvulkan_intel-32bit"]),
            (Family::Suse, GpuVendor::Nvidia) => return None,
        }
    }
    let list = packages.join(" ");
    Some(match family {
        Family::Arch => format!("sudo pacman -S --needed {list}"),
        Family::Debian | Family::Ubuntu => {
            format!(
                "sudo dpkg --add-architecture i386 && sudo apt update && sudo apt install {list}"
            )
        }
        Family::Fedora => format!("sudo dnf install {list}"),
        Family::Suse => format!("sudo zypper install {list}"),
    })
}
