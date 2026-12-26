//! Trimmed Lucide icon asset source for Irori.
//!
//! Passing `gpui_kit::assets::AllAssets` embeds all 1,830 Lucide SVGs (~720 KiB
//! of 100%-resident `.rodata` in `RssFile`). Embedding only the icons actually
//! referenced by Irori via `gpui_kit::assets::icon_assets!` composed with
//! `gpui_kit::assets::Assets` (which supplies GPUI Component's built-in icons)
//! lets LTO dead-strip the ~1,540 unused SVGs while keeping a unit test to
//! guarantee every `IconName::*` reference across the workspace stays bundled.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

macro_rules! define_irori_icons {
    ($($icon:ident),* $(,)?) => {
        gpui_kit::assets::icon_assets!(IroriIcons, [$($icon),*]);

        #[cfg(test)]
        const BUNDLED_ICON_NAMES: &[&str] = &[$(stringify!($icon)),*];
    };
}

define_irori_icons!(
    Activity,
    Anchor,
    AppWindow,
    ArchiveRestore,
    ArrowDown,
    ArrowDownAZ,
    ArrowDownUp,
    ArrowLeft,
    ArrowLeftRight,
    ArrowRight,
    ArrowUp,
    AudioWaveform,
    Axe,
    Ban,
    BatteryCharging,
    BatteryFull,
    BatteryLow,
    BatteryMedium,
    Bell,
    Biohazard,
    Bluetooth,
    BluetoothOff,
    Bomb,
    BookOpen,
    Bookmark,
    BookmarkPlus,
    Bot,
    BowArrow,
    Brain,
    BrushCleaning,
    Bug,
    Building2,
    Cable,
    CalendarClock,
    CalendarDays,
    Camera,
    Car,
    Castle,
    Cat,
    ChartColumn,
    Check,
    ChessKnight,
    ChessPawn,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronsDown,
    ChevronsLeft,
    ChevronsUp,
    Circle,
    CircleAlert,
    CircleArrowDown,
    CircleArrowUp,
    CircleCheck,
    CircleDashed,
    CircleMinus,
    CirclePause,
    CirclePlay,
    CircleQuestionMark,
    CircleStop,
    CircleUser,
    CircleX,
    Clapperboard,
    ClipboardPaste,
    Clock,
    Close,
    Cloud,
    CloudDownload,
    CloudUpload,
    Coffee,
    Combine,
    Command,
    Compass,
    Copy,
    Cpu,
    Crosshair,
    Crown,
    DatabaseBackup,
    Dices,
    Disc,
    DoorOpen,
    Download,
    Drama,
    Ellipsis,
    EllipsisVertical,
    ExternalLink,
    Eye,
    EyeOff,
    FastForward,
    File,
    FileArchive,
    FileBraces,
    FileSearch,
    FileSpreadsheet,
    FileText,
    Flag,
    Flame,
    FlaskConical,
    Flower2,
    Folder,
    FolderDown,
    FolderInput,
    FolderOpen,
    FolderPlus,
    FolderSearch,
    FolderSymlink,
    FolderX,
    GalleryVerticalEnd,
    Gamepad,
    Gamepad2,
    GamepadDirectional,
    Gauge,
    Gem,
    Ghost,
    Globe,
    Gpu,
    Grid2x2,
    Grid3x3,
    GripVertical,
    Hammer,
    Handshake,
    HardDrive,
    HardDriveDownload,
    Headphones,
    Heart,
    Hourglass,
    House,
    Image,
    ImageDown,
    ImageOff,
    Images,
    Import,
    Info,
    Joystick,
    Key,
    KeyRound,
    Keyboard,
    Layers,
    LayoutDashboard,
    LayoutGrid,
    LayoutPanelLeft,
    LibraryBig,
    Library,
    Smartphone,
    Lightbulb,
    Link,
    Link2,
    Link2Off,
    List,
    ListChecks,
    ListFilter,
    ListX,
    Loader,
    LoaderCircle,
    Lock,
    LockOpen,
    LogIn,
    LogOut,
    Map,
    Maximize,
    Maximize2,
    Medal,
    Megaphone,
    MemoryStick,
    MessageSquare,
    Mic,
    MicOff,
    Milestone,
    Minimize,
    Minus,
    Monitor,
    MonitorOff,
    Moon,
    MoonStar,
    Mountain,
    Music,
    Newspaper,
    NotebookPen,
    Orbit,
    Package,
    PackageOpen,
    Palette,
    PanelLeft,
    PanelLeftClose,
    PanelLeftOpen,
    PanelRightOpen,
    PanelTop,
    Pause,
    PawPrint,
    Pencil,
    Pickaxe,
    Pin,
    PinOff,
    Plane,
    Play,
    Plus,
    Power,
    PowerOff,
    Puzzle,
    Radio,
    RefreshCw,
    Replace,
    Rocket,
    RotateCcw,
    RotateCw,
    Route,
    Rows3,
    Save,
    Scaling,
    ScrollText,
    Search,
    SearchX,
    Server,
    Settings,
    Settings2,
    Shield,
    ShieldAlert,
    ShieldBan,
    ShieldCheck,
    ShieldOff,
    ShoppingBag,
    SkipBack,
    SkipForward,
    Skull,
    SlidersHorizontal,
    SlidersVertical,
    Snowflake,
    Sofa,
    Sparkles,
    Speaker,
    Sprout,
    Square,
    SquareTerminal,
    Star,
    StarFill,
    StarOff,
    Stethoscope,
    StickyNote,
    Store,
    Sun,
    Swords,
    Tag,
    Tags,
    Target,
    Tent,
    Terminal,
    TextWrap,
    Timer,
    Trash,
    Trees,
    TrendingDown,
    TrendingUp,
    TriangleAlert,
    Trophy,
    Tv,
    Undo2,
    Ungroup,
    Unlink,
    Upload,
    User,
    Users,
    Utensils,
    Vibrate,
    Video,
    Volume2,
    VolumeOff,
    VolumeX,
    WandSparkles,
    Wifi,
    WifiOff,
    WindowClose,
    WindowMaximize,
    WindowMinimize,
    WindowRestore,
    Wine,
    Wrench,
    X,
    Zap,
    ZoomIn,
    ZoomOut,
);

/// Asset source serving Irori's trimmed icon subset plus GPUI Component's
/// default built-in icons.
#[derive(Clone, Copy, Debug, Default)]
pub struct IroriAssets;

impl AssetSource for IroriAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        if let Some(bytes) = IroriIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = IroriIcons.list(path)?;
        for item in gpui_kit::assets::Assets.list(path)? {
            if !names.contains(&item) {
                names.push(item);
            }
        }
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    use super::*;

    fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn all_workspace_icon_names_are_bundled() {
        let workspace_crates = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates/ parent");
        let bundled: BTreeSet<&str> = BUNDLED_ICON_NAMES.iter().copied().collect();
        let mut files = Vec::new();
        for entry in fs::read_dir(workspace_crates)
            .expect("read crates/")
            .flatten()
        {
            let src = entry.path().join("src");
            if src.is_dir() {
                collect_rs_files(&src, &mut files);
            }
        }
        assert!(!files.is_empty(), "expected workspace Rust source files");

        let mut referenced = BTreeSet::new();
        for file in files {
            let content = fs::read_to_string(&file).expect("read source file");
            let mut rest = content.as_str();
            while let Some((_, after)) = rest.split_once("IconName::") {
                let ident_len = after
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                let ident = after.get(..ident_len).unwrap_or_default();
                if ident.starts_with(|c: char| c.is_ascii_uppercase()) && ident != "ALL" {
                    referenced.insert(ident.to_owned());
                }
                rest = after.get(ident_len..).unwrap_or_default();
            }
        }

        let missing: Vec<&str> = referenced
            .iter()
            .map(String::as_str)
            .filter(|name| !bundled.contains(name))
            .collect();
        assert!(
            missing.is_empty(),
            "IconName variants referenced in crates/*/src/ but missing from crates/irori/src/icons.rs: {missing:?}"
        );
    }

    #[test]
    fn irori_assets_loads_bundled_and_default_component_icons() {
        use gpui_kit::assets::IconName;
        for icon in [
            IconName::Gamepad2,
            IconName::Settings,
            IconName::Search,
            IconName::ChevronDown,
            IconName::WindowClose,
        ] {
            let path = icon.path();
            let loaded = IroriAssets
                .load(path.as_ref())
                .expect("asset load should not error");
            assert!(
                loaded.is_some_and(|b| !b.is_empty()),
                "expected non-empty SVG for {icon:?} ({path})"
            );
        }
    }
}
