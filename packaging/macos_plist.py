"""macOS Info.plist metadata shared between `packaging/package.py` and Nix."""

# Windows files Irori opens in a game's Wine prefix
# (`irori_runtime::windows_file::EXTENSIONS`).
WINDOWS_FILE_EXTENSIONS = ["exe", "msi", "bat", "cmd", "reg"]


def macos_info(version: str) -> dict:
    """Info.plist of Irori.app: the `irori://` scheme, and Windows files
    offered under Finder's "Open With" ("Alternate": Irori never takes them
    over from the user's current app)."""
    return {
        "CFBundleName": "Irori",
        "CFBundleDisplayName": "Irori",
        "CFBundleIdentifier": "app.irori.Irori",
        "CFBundleExecutable": "irori",
        "CFBundlePackageType": "APPL",
        "CFBundleVersion": version,
        "CFBundleShortVersionString": version,
        "LSMinimumSystemVersion": "12.0",
        "LSApplicationCategoryType": "public.app-category.games",
        "NSHighResolutionCapable": True,
        "NSPrincipalClass": "NSApplication",
        "CFBundleURLTypes": [
            {
                "CFBundleURLName": "Irori game launcher",
                "CFBundleTypeRole": "Viewer",
                "CFBundleURLSchemes": ["irori"],
            }
        ],
        "CFBundleDocumentTypes": [
            {
                "CFBundleTypeName": "Windows program",
                "CFBundleTypeRole": "Viewer",
                "LSHandlerRank": "Alternate",
                "CFBundleTypeExtensions": WINDOWS_FILE_EXTENSIONS,
            }
        ],
        "NSDownloadsFolderUsageDescription": (
            "Irori reads downloaded installers and game archives you choose from your Downloads folder."
        ),
        "NSDesktopFolderUsageDescription": (
            "Irori accesses game installers and files you select from your Desktop."
        ),
        "NSDocumentsFolderUsageDescription": (
            "Irori accesses game saves, configs, and installers you select from your Documents folder."
        ),
    }
