//! Trimmed Lucide icon asset source for Irori.
//!
//! Passing `gpui_kit::assets::AllAssets` embeds all 1,830 Lucide SVGs (~720 KiB
//! of 100%-resident `.rodata` in `RssFile`). Embedding only the icons actually
//! referenced by Irori via `gpui_kit::assets::icon_assets!` composed with
//! `gpui_kit::assets::Assets` (which supplies GPUI Component's built-in icons)
//! lets LTO dead-strip the ~1,540 unused SVGs while keeping a unit test to
//! guarantee every `IconName::*` reference across the workspace stays bundled.

use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::{AssetSource, Global, Result, SharedString};
use irori_ui::components::{
    GOOGLE_SVG, PROTONDB_SVG, StoreLogo, SystemLogo, mark_svg, wordmark_svg,
};
use parking_lot::RwLock;

/// Asset path prefix covering Lucide icons, `StoreLogo`, `SystemLogo`, and brand marks.
#[cfg(any(test, feature = "feature-extensions"))]
pub const ICON_ASSET_PREFIX: &str = "icons/";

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
    Calendar,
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
    ThumbsUp,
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
    UserRound,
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

pub use irori_packs::composition::IconOverlayStore;

/// GPUI global handle to the shared [`IconOverlayStore`] for live swaps and atlas eviction.
#[derive(Clone, Default)]
pub struct IconOverlayHandle(pub Arc<RwLock<IconOverlayStore>>);

impl Global for IconOverlayHandle {}

#[cfg(any(test, feature = "feature-extensions"))]
impl IconOverlayHandle {
    pub fn swap(&self, next: IconOverlayStore, cx: &mut gpui_kit::App) -> usize {
        *self.0.write() = next;
        evict_icon_caches(cx)
    }

    pub fn clear(&self, cx: &mut gpui_kit::App) -> usize {
        self.0.write().clear();
        evict_icon_caches(cx)
    }
}

#[cfg(any(test, feature = "feature-extensions"))]
fn evict_icon_caches(cx: &mut gpui_kit::App) -> usize {
    let evicted = cx.evict_svg_prefix(ICON_ASSET_PREFIX);
    irori_ui::components::clear_system_logo_cache(cx);
    irori_ui::components::clear_wordmark_cache(cx);
    cx.refresh_windows();
    evicted
}

#[derive(Clone, Debug, Default)]
pub struct IroriAssets {
    overlay: Option<Arc<RwLock<IconOverlayStore>>>,
}

impl IroriAssets {
    pub fn bundled() -> Self {
        Self { overlay: None }
    }

    pub fn with_overlay(overlay: Arc<RwLock<IconOverlayStore>>) -> Self {
        Self {
            overlay: Some(overlay),
        }
    }

    pub fn shared() -> (IconOverlayHandle, Self) {
        let handle = IconOverlayHandle::default();
        (handle.clone(), Self::with_overlay(handle.0))
    }

    fn load_embedded(path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(stem) = path
            .strip_prefix("icons/stores/")
            .and_then(|s| s.strip_suffix(".svg"))
        {
            return Ok(StoreLogo::from_asset_id(stem).map(|logo| Cow::Borrowed(logo.svg())));
        }
        if let Some(stem) = path
            .strip_prefix("icons/systems/")
            .and_then(|s| s.strip_suffix(".svg"))
        {
            return Ok(SystemLogo::raw_svg(stem).map(Cow::Owned));
        }
        match path {
            "icons/brand/mark.svg" => return Ok(Some(Cow::Owned(mark_svg()))),
            "icons/brand/wordmark.svg" => return Ok(Some(Cow::Owned(wordmark_svg()))),
            "icons/brand/protondb.svg" => return Ok(Some(Cow::Borrowed(PROTONDB_SVG))),
            "icons/brand/google.svg" => return Ok(Some(Cow::Borrowed(GOOGLE_SVG))),
            _ => {}
        }
        if let Some(bytes) = IroriIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }
}

impl AssetSource for IroriAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        if let Some(overlay) = &self.overlay
            && let Some(bytes) = overlay.read().get(path)
        {
            return Ok(Some(Cow::Owned(bytes.to_vec())));
        }
        Self::load_embedded(path)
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
#[path = "icons_tests.rs"]
mod tests;
