use gpui_kit::SharedString;
use irori_runtime::DxTool;
use irori_ui::i18n::t;

pub(super) use super::primitives::opt;
pub use super::primitives::{ChoiceOption, ChoiceValue, FieldSection, Label, Scope, TextKind};

/// Fields rendered by dedicated editors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomKind {
    /// Wine/Proton build picker fed by `irori_runtime::wine_installations`.
    WineVersion,
    /// `KEY=VALUE` environment variable rows.
    EnvVars,
    /// Wine DLL override rows: a DLL and its load mode.
    DllOverrides,
    /// Wrapper command rows.
    Wrappers,
    /// GOG cloud-save locations.
    GogSaves,
    /// Theme picker from the theme registry.
    ThemeName,
    /// Graphics card picker fed by `irori_runtime::graphics`.
    GpuCard,
    /// The graphics card Windows hides from a game, fed by
    /// `Backend::hideable_gpus`.
    HiddenGpu,
    /// Release picker of a tool installed into Wine prefixes.
    ToolVersion(DxTool),
    /// Release picker for DXMT (`3Shain/dxmt`) builtin releases on macOS.
    DxmtVersion,
    /// Base font size slider (interface zoom).
    FontSize,
    /// Accent colour picker, with the theme's or system's accent as default.
    AccentColor,
    /// Interface typeface from the installed font families.
    FontFamily,
    /// A 0 to 100 percent slider.
    Percent,
    /// Download speed cap in KB/s with quick speed preset chips.
    DownloadSpeed,
    /// Network connectivity mode as a 3-way segmented control with live mode hint.
    NetworkMode,
    /// System tray icon mode as a unified capsule selector (`Off`, `Show`, `Generic`, `Silhouette`).
    TrayIcon,
    /// Per-game controller remap profile selector (follow global / off / named profile).
    ControllerProfile,
    /// Optional Linux SC Controller (`scc-daemon`) per-game profile selector.
    ScControllerProfile,
    /// Per-game override for Linux `/dev/uinput` virtual Xbox 360 controller.
    VirtualXboxPad,
    /// Winetricks prefix profile selector (`None | Gaming | Custom…`).
    PrefixProfile,
    /// Visual miniature wireframe cards for Big Picture Home layout.
    BigPictureLayout,
    /// Visual cover-shape silhouette cards for Big Picture (`Original`, `Portrait`, `Square`, `Landscape`).
    BigPictureCoverShape,
    /// Visual theme palette cards for Big Picture.
    BigPictureTheme,
    /// Circular tactile accent swatches + `Auto (Artwork)` gradient swatch for Big Picture.
    BigPictureAccent,
    /// Custom UI navigation sound pack folder picker for Big Picture.
    BigPictureSoundPack,
}

/// Rows rendered by a self-contained panel (status plus actions) instead of
/// a single bound value. Their paths start with `panel.`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelKind {
    /// Connected controllers with a refresh button.
    Controllers,
    /// What the in-game overlay can do on this computer.
    Overlay,
    /// Manual cloud-save synchronisation of one game.
    SaveSync,
    /// One game's cover, background and logo, and fetching its details again.
    Artwork,
    /// Programs started alongside the game.
    LaunchPrograms,
    /// The user's own actions beside the game's Play button.
    UserActions,
    /// Launch presets: apply, save, apply to several games.
    LaunchPresets,
    /// Ludusavi: where it was found, or how to get it.
    Ludusavi,
    /// Ludusavi backups of one game.
    SaveBackups,
    /// The replay buffer's recorder, ways to save a clip and memory use.
    Replay,
    /// Per-game Performance HUD overrides (MangoHud on Linux, Metal HUD on macOS).
    PerformanceHud,
    /// Per-game OptiScaler upscaling bridge in a game's Performance section.
    Optiscaler,
    /// Sunshine: found or not, its login, syncing now, the last sync.
    Sunshine,
    /// IGDB: the user's Twitch application, saving and forgetting it.
    Igdb,
    /// LaunchBox's stored game list: its size, and removing it while off.
    LaunchBox,
    /// Inline 1-click backlog fill row beneath `Fill missing artwork`.
    ArtworkBacklog,
    ScoreRefresh,
    /// Optional ScreenScraper account and download settings.
    ScreenScraper,
    /// A Steam game's launch options in Steam itself.
    SteamLaunchOptions,
    /// How a game's next launch starts: command, wrappers, variables.
    HowItStarts,
    /// One game's umu id: the one used, its source, a database search.
    Umu,
    /// What each controller button does, drawn on the controller, with the
    /// buttons' jobs changeable.
    ButtonMap,
    /// Per-controller in-game remap profiles exported via `SDL_GAMECONTROLLERCONFIG`.
    GameRemaps,
    /// Live 60Hz controller tester (sticks, circularity, triggers, polling, rumble).
    ControllerTest,
    /// The quick launcher's shortcut: its keys, or the lines to bind.
    QuickLaunch,
    /// Named folders games install into, and moving their games.
    LibraryFolders,
    /// Store games removed from the library, and bringing them back.
    RemovedGames,
    /// Shortcut card opening the live Library -> Look popover.
    LibraryLookShortcut,
    /// Toggle chips controlling global default Details rows on game pages.
    DefaultDetailRows,
    /// Toggle chips controlling which extra details appear on achievement unlock cards.
    AchievementDetails,
    /// Windows sandbox status badge and 1-click setup or removal controls.
    WindowsSandbox,
    /// Per-store default sandbox isolation settings (`iroriStoreSandbox`).
    StoreSandbox,
    /// Optional cloud debrid provider selector and sealed API key manager.
    WebDebrid,
}

/// How [`SettingsForm`] lays out a [`PanelKind`] relative to surrounding group cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelLayoutMode {
    /// Mounted edge-to-edge without a group heading or enclosing card.
    FullBleed,
    /// Mounted inline inside the group card with horizontal/vertical padding.
    Inline,
    /// Mounted directly in the section column with its own heading when paired with other fields.
    Standalone,
    /// Rendered inside a normal labelled `field_row`.
    Standard,
}

impl PanelKind {
    pub const fn layout_mode(self) -> PanelLayoutMode {
        match self {
            Self::ButtonMap
            | Self::GameRemaps
            | Self::Controllers
            | Self::ControllerTest
            | Self::Overlay
            | Self::Artwork => PanelLayoutMode::FullBleed,
            Self::LibraryLookShortcut
            | Self::DefaultDetailRows
            | Self::LibraryFolders
            | Self::RemovedGames
            | Self::QuickLaunch
            | Self::Replay
            | Self::Sunshine
            | Self::AchievementDetails
            | Self::LaunchPresets
            | Self::LaunchPrograms
            | Self::UserActions
            | Self::Igdb
            | Self::LaunchBox
            | Self::ScoreRefresh
            | Self::ArtworkBacklog
            | Self::ScreenScraper
            | Self::WebDebrid => PanelLayoutMode::Inline,
            Self::PerformanceHud | Self::Optiscaler => PanelLayoutMode::Standalone,
            Self::SaveSync
            | Self::Ludusavi
            | Self::SaveBackups
            | Self::SteamLaunchOptions
            | Self::HowItStarts
            | Self::Umu
            | Self::WindowsSandbox
            | Self::StoreSandbox => PanelLayoutMode::Standard,
        }
    }
}

impl FieldKind {
    pub const fn panel_layout(self) -> Option<PanelLayoutMode> {
        match self {
            Self::Panel(kind) => Some(kind.layout_mode()),
            _ => None,
        }
    }
}

/// One-shot maintenance commands listed alongside fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionKind {
    ResetSettings,
    /// Make Irori the program that opens Windows files (Linux).
    OpenWindowsFiles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Toggle,
    Text(TextKind),
    Choice(&'static [ChoiceOption]),
    Custom(CustomKind),
    Action(ActionKind),
    Panel(PanelKind),
}

/// A field is only editable while the boolean at `path` equals `equals`;
/// otherwise it is shown disabled with the reason at `reason` (a
/// translation key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Condition {
    pub path: &'static str,
    pub equals: bool,
    pub reason: &'static str,
}

pub(super) const fn when(path: &'static str, equals: bool, reason: &'static str) -> Condition {
    Condition {
        path,
        equals,
        reason,
    }
}

/// Something about the computer or the game a field needs. Unlike a
/// [`Condition`] it isn't a setting the user can flip here, so the reason
/// says what is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Linux-only feature with a generic message on other operating systems.
    Linux,
    /// Linux-only GPU picker: points macOS and Windows users to the OS graphics settings.
    LinuxGpu,
    /// More than one graphics card.
    SeveralGpus,
    /// No graphics card chosen in `iroriGpu` (it replaces this field).
    NoChosenGpu,
    /// A card on NVIDIA's own driver.
    NvidiaDriver,
    /// What NVIDIA Smooth Motion needs.
    SmoothMotion,
    /// A frame generation layer: lsfg-vk 2 with Lossless Scaling's DLL, or
    /// MAKO.
    Lsfg,
    /// A game run through Wine or Proton (or the defaults every game shares).
    WindowsGame,
    /// Feral GameMode's `gamemoderun` wrapper on `$PATH` (Linux).
    GameMode,
}

/// What [`Need::blocker`] looks at.
#[derive(Debug, Clone, Copy)]
pub struct NeedContext<'a> {
    pub host: irori_core::HostPlatform,
    /// `None` while the graphics cards are looked for.
    pub graphics: Option<&'a irori_runtime::graphics::HostGraphics>,
    /// A graphics card is chosen for the game.
    pub chosen_gpu: bool,
    /// One game's settings, installed as this system's own build.
    pub native_game: bool,
    /// `None` while `gamemoderun` is being probed; `Some(false)` when absent.
    pub gamemode_available: Option<bool>,
    /// Whether `useGameMode` is currently active for the target.
    pub use_game_mode: bool,
}

impl Need {
    /// Translation key of why the field can't apply; `None` when it can.
    pub fn blocker(self, cx: &NeedContext<'_>) -> Option<&'static str> {
        use irori_core::HostPlatform;
        use irori_runtime::graphics::{LsfgBlocker, SmoothMotionBlocker};
        let probing = "settings.needs.probing";
        match self {
            Need::Linux => match cx.host {
                HostPlatform::Linux => None,
                HostPlatform::Mac | HostPlatform::Windows => Some("settings.needs.linux"),
            },
            Need::LinuxGpu => match cx.host {
                HostPlatform::Linux => None,
                HostPlatform::Mac => Some("settings.needs.linux_mac"),
                HostPlatform::Windows => Some("settings.needs.linux_windows"),
            },
            Need::SeveralGpus => match cx.graphics {
                None => Some(probing),
                // A card chosen earlier stays changeable, so it can be undone.
                Some(g) if g.adapters.len() < 2 && !cx.chosen_gpu => {
                    Some("settings.needs.several_gpus")
                }
                Some(_) => None,
            },
            Need::NoChosenGpu => cx.chosen_gpu.then_some("settings.needs.no_chosen_gpu"),
            Need::NvidiaDriver => match cx.graphics {
                None => Some(probing),
                Some(g) if !g.has_nvidia_driver() => Some("settings.needs.nvidia"),
                Some(_) => None,
            },
            Need::SmoothMotion => match cx.graphics.map(|g| g.smooth_motion_blocker()) {
                None => Some(probing),
                Some(None) => None,
                Some(Some(SmoothMotionBlocker::NoNvidia)) => Some("settings.needs.nvidia"),
                Some(Some(SmoothMotionBlocker::OldCard)) => Some("settings.needs.rtx_40"),
                Some(Some(SmoothMotionBlocker::OldDriver)) => Some("settings.needs.nvidia_575"),
            },
            Need::Lsfg => match cx.graphics.map(|g| g.frame_generation_blocker()) {
                None => Some(probing),
                Some(None) => None,
                Some(Some(LsfgBlocker::NotInstalled)) => Some("settings.needs.lsfg"),
                Some(Some(LsfgBlocker::Outdated)) => Some("settings.needs.lsfg_update"),
                Some(Some(LsfgBlocker::NoLosslessScaling)) => {
                    Some("settings.needs.lossless_scaling")
                }
            },
            Need::WindowsGame => cx.native_game.then_some("settings.needs.windows_game"),
            Need::GameMode => match cx.gamemode_available {
                // Keep an already-enabled toggle editable so imported or synced
                // settings can always be turned off on hosts without gamemoderun.
                Some(false) if !cx.use_game_mode => Some("settings.needs.gamemode"),
                _ => None,
            },
        }
    }
}

/// Static description of one setting. Text members are translation keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldSpec {
    /// JSON path of the value; unique identifier of the field.
    pub path: &'static str,
    /// Translation key of the label.
    pub label: &'static str,
    /// Translation key of one or two sentences under the label; empty for
    /// none.
    pub help: &'static str,
    /// Translation key of the plain-language hover tooltip; empty for none.
    pub tooltip: &'static str,
    /// Extra search terms, in English (they match in every language).
    pub keywords: &'static [&'static str],
    pub section: FieldSection,
    /// Translation key of the sub-heading within the section.
    pub group: &'static str,
    pub kind: FieldKind,
    pub scope: Scope,
    /// Short qualifier shown next to the label ("Epic", "Restart required").
    pub tag: Option<Label>,
    pub placeholder: Option<Label>,
    pub requires: &'static [Condition],
    /// What the computer or game must have; checked before `requires`.
    pub needs: &'static [Need],
    /// In a game's settings, only shown when the game is installed as this
    /// system's own build (Linux on Linux, Mac on macOS); a field shared
    /// with the game defaults shows there too.
    pub native_only: bool,
    /// Flip the switch's visual state relative to the stored boolean
    /// (for example a stored `disable*` or `no*` flag shown with a positive label).
    pub inverted: bool,
}

impl FieldSpec {
    pub(super) const fn new(
        path: &'static str,
        label: &'static str,
        section: FieldSection,
        group: &'static str,
        kind: FieldKind,
        scope: Scope,
    ) -> Self {
        Self {
            path,
            label,
            help: "",
            tooltip: "",
            keywords: &[],
            section,
            group,
            kind,
            scope,
            tag: None,
            placeholder: None,
            requires: &[],
            needs: &[],
            native_only: false,
            inverted: false,
        }
    }

    pub(super) const fn help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }

    pub(super) const fn tooltip(mut self, tooltip: &'static str) -> Self {
        self.tooltip = tooltip;
        self
    }

    pub(super) const fn keywords(mut self, keywords: &'static [&'static str]) -> Self {
        self.keywords = keywords;
        self
    }

    pub(super) const fn tag(mut self, tag: Label) -> Self {
        self.tag = Some(tag);
        self
    }

    pub(super) const fn placeholder(mut self, placeholder: Label) -> Self {
        self.placeholder = Some(placeholder);
        self
    }

    pub(super) const fn requires(mut self, requires: &'static [Condition]) -> Self {
        self.requires = requires;
        self
    }

    pub(super) const fn needs(mut self, needs: &'static [Need]) -> Self {
        self.needs = needs;
        self
    }

    pub(super) const fn native_only(mut self) -> Self {
        self.native_only = true;
        self
    }

    pub(super) const fn inverted(mut self) -> Self {
        self.inverted = true;
        self
    }

    /// The label in the interface language.
    pub fn label_text(&self) -> SharedString {
        t(self.label)
    }

    /// The help text in the interface language; empty when there is none.
    pub fn help_text(&self) -> SharedString {
        if self.help.is_empty() {
            SharedString::default()
        } else {
            t(self.help)
        }
    }

    /// The hover tooltip in the interface language; empty when there is none.
    pub fn tooltip_text(&self) -> SharedString {
        if self.tooltip.is_empty() {
            SharedString::default()
        } else {
            t(self.tooltip)
        }
    }

    /// The group heading in the interface language.
    pub fn group_text(&self) -> SharedString {
        t(self.group)
    }

    /// The placeholder in the interface language; empty when there is none.
    pub fn placeholder_text(&self) -> SharedString {
        self.placeholder.map(Label::text).unwrap_or_default()
    }

    /// Every translation key the field refers to.
    pub fn keys(&self) -> impl Iterator<Item = &'static str> + '_ {
        let labels = [self.tag, self.placeholder]
            .into_iter()
            .flatten()
            .chain(match self.kind {
                FieldKind::Choice(options) => options.iter().map(|o| o.label).collect(),
                _ => Vec::new(),
            })
            .filter_map(|l| match l {
                Label::Key(k) => Some(k),
                Label::Verbatim(_) => None,
            });
        [
            self.label,
            self.help,
            self.tooltip,
            self.group,
            self.section.label_key(),
        ]
        .into_iter()
        .filter(|k| !k.is_empty())
        .chain(self.requires.iter().map(|c| c.reason))
        .chain(labels)
    }

    /// Key stored in a game's override map: the first path segment.
    pub fn override_key(&self) -> &'static str {
        crate::override_key(self.path)
    }

    /// Whether the field is shown for application settings, game defaults
    /// (`game == false`) or one game (`game == true`).
    pub fn supported_on_host(&self) -> bool {
        use irori_core::HostPlatform;
        let host = HostPlatform::current();
        let mac_only = matches!(
            self.path,
            "enableMsync"
                | "wineCrossoverBottle"
                | "advertiseAvxForRosetta"
                | "iroriRetinaMode"
                | "iroriCrossoverBottlesPath"
                | "iroriRosetta"
                | "iroriMetalFxDlss"
                | "iroriUseDxmt"
                | "iroriDxmtVersion"
        );
        if mac_only && host != HostPlatform::Mac {
            return false;
        }
        // Windows' own graphics preference stands in for the card chooser
        // there, which only Linux can apply.
        match self.path {
            "iroriWindowsGpu" | "iroriHideGpu" | "panel.windows-sandbox" | "iroriGogLaunchMode" => {
                return host == HostPlatform::Windows;
            }
            "iroriSandbox.noNetwork" | "iroriSandbox.noHome" | "panel.store-sandbox" => {
                return matches!(host, HostPlatform::Linux | HostPlatform::Windows);
            }
            "iroriGpu" if host == HostPlatform::Windows => return false,
            _ => {}
        }
        // Legacy MangoHud, DXVK FPS counter, and duplicate gamescope FPS
        // limiter controls are superseded by Performance HUD and the unified
        // Frame rate & VSync block; their FieldSpec entries stay registered so
        // presets and legacy overrides still resolve cleanly.
        if matches!(
            self.path,
            "showMangohud"
                | "iroriMangohudHidden"
                | "showFps"
                | "gamescope.enableLimiter"
                | "gamescope.fpsLimiter"
        ) {
            return false;
        }
        // Per-game Performance HUD is available on Linux (MangoHud) and macOS
        // (Metal HUD), hidden on Windows.
        if self.path == "panel.performance-hud" {
            return irori_core::HudBackend::current().is_supported();
        }
        // Broken Linux anti-cheat override is Linux-only.
        if self.path == "allowInstallationBrokenAnticheat" {
            return host == HostPlatform::Linux;
        }
        // A portable Irori never adds itself to the Start/app menu or registers
        // host file-type associations pointing at a movable executable.
        if matches!(
            self.path,
            "addStartMenuShortcuts" | "action.open-windows-files"
        ) && irori_core::paths::is_portable()
        {
            return false;
        }
        // gpu-screen-recorder, which the replay buffer runs, is Linux only.
        // Only Linux desktops let Irori make itself the program for Windows
        // files (`irori_services::can_open_windows_files_by_default`).
        if (self.path == "panel.replay"
            || self.path.starts_with("iroriReplay.")
            || self.path == "action.open-windows-files")
            && host != HostPlatform::Linux
        {
            return false;
        }
        if host == HostPlatform::Linux {
            return true;
        }
        if self.path.starts_with("gamescope.")
            || self.path.starts_with("iroriLsfg.")
            || matches!(
                self.path,
                "useGameMode"
                    | "showMangohud"
                    | "iroriMangohudHidden"
                    | "iroriFpsLimiter"
                    | "iroriFpsLimitMethod"
                    | "iroriVsync"
                    | "iroriNvidiaReflex"
                    | "iroriSmoothMotion"
                    | "nvidiaPrime"
                    | "enableFsync"
                    | "iroriNtsync"
                    | "enableFSR"
                    | "maxSharpness"
                    | "enableWineWayland"
                    | "enableHDR"
                    | "iroriWineDpi"
                    | "enableWoW64"
                    | "iroriProtonPreferSdl"
                    | "eacRuntime"
                    | "battlEyeRuntime"
                    | "disableUMU"
                    | "iroriUmuId"
                    | "panel.umu"
                    | "steamRuntime"
                    | "preferSystemLibs"
                    | "autoInstallDxvk"
                    | "autoInstallVkd3d"
                    | "autoInstallDxvkNvapi"
                    | "iroriDxvkVersion"
                    | "iroriVkd3dVersion"
                    | "iroriCncDdraw"
                    | "iroriDescriptorHeap"
                    | "iroriDlssUpgrade"
                    | "iroriDlssIndicator"
                    | "iroriFsr4Upgrade"
                    | "iroriXessUpgrade"
                    | "downloadProtonToSteam"
                    | "iroriProtonCpuLevel"
                    | "showValveProton"
                    | "iroriShaderCacheSize"
                    | "iroriSteamOverlay"
            )
        {
            return false;
        }
        host != HostPlatform::Windows
            || (self.section != FieldSection::Wine
                && self.path != "iroriCompatToolsPath"
                && self.path != "defaultWinePrefixDir")
    }

    /// Whether the field applies to a Steam game. On Linux, Performance,
    /// Gamescope, Frame Rate/VSync, GameMode, GPU selection, and Proton
    /// Display/Upscaler options are composed into Steam Launch Options
    /// alongside MangoHud, Frame Generation, vkBasalt, ReShade, OptiScaler,
    /// and Mods. On Windows, RTSS frame rate limits apply automatically to
    /// Steam games too. Wine runner/prefix settings and Irori's process log
    /// stay exclusive to non-Steam games.
    pub fn applies_to_steam(&self) -> bool {
        let windows_steam_perf =
            cfg!(target_os = "windows") && matches!(self.path, "enableDXVKFpsLimit" | "DXVKFpsCap");
        let linux_steam_perf = cfg!(target_os = "linux")
            && (self.path.starts_with("gamescope.")
                || matches!(
                    self.path,
                    "enableDXVKFpsLimit"
                        | "DXVKFpsCap"
                        | "iroriFpsLimiter"
                        | "iroriFpsLimitMethod"
                        | "iroriVsync"
                        | "useGameMode"
                        | "enableWineWayland"
                        | "enableHDR"
                        | "enableFSR"
                        | "maxSharpness"
                        | "iroriGpu"
                        | "nvidiaPrime"
                        | "iroriNvidiaReflex"
                        | "iroriDlssUpgrade"
                        | "iroriDlssIndicator"
                        | "iroriFsr4Upgrade"
                        | "iroriXessUpgrade"
                ));
        windows_steam_perf
            || linux_steam_perf
            || self.path.starts_with("iroriReplay.")
            || matches!(
                self.path,
                "panel.replay"
                    | "panel.performance-hud"
                    | "panel.optiscaler"
                    | "launcherArgs"
                    | "iroriInSunshine"
                    | "iroriDiscordPresence"
                    | "beforeLaunchScriptPath"
                    | "iroriBeforeLaunchScriptAlongside"
                    | "afterLaunchScriptPath"
                    | "panel.launchPrograms"
                    | "panel.actions"
                    | "iroriLudusaviAutoBackup"
                    | "iroriLudusaviInterval"
                    | "panel.save-backups"
                    | "panel.artwork"
                    | "panel.steamLaunchOptions"
                    | "iroriControllerProfile"
                    | "iroriScControllerProfile"
                    | "iroriVirtualXboxPad"
            )
    }

    /// Whether the field applies to a Steam game given whether optional
    /// Aurelia launches are enabled (`steam_use_aurelia && steam_aurelia_launch`).
    /// When Aurelia launches the game, Irori forwards wrappers, environment
    /// variables, GameMode, and the per-game Aurelia Steam mode.
    pub fn applies_to_steam_for(&self, aurelia_launch: bool) -> bool {
        self.applies_to_steam()
            || (aurelia_launch
                && matches!(
                    self.path,
                    "iroriAureliaSteamMode"
                        | "wrapperOptions"
                        | "enviromentOptions"
                        | "useGameMode"
                ))
    }

    pub fn applies_to_game(&self, per_game: bool) -> bool {
        match self.scope {
            Scope::App => false,
            Scope::Shared => true,
            Scope::GameOnly => per_game,
        }
    }

    /// Whether every whitespace-separated token of `query` occurs in the
    /// label, help, group, section or tag (in the interface language or in
    /// English), the keywords or the path (case- and accent-insensitive).
    pub fn matches(&self, query: &str) -> bool {
        let folded = irori_services::search::fold(query);
        if folded.is_empty() {
            return false;
        }
        let haystack = self.haystack();
        folded.split(' ').all(|t| haystack.contains(t))
    }

    fn haystack(&self) -> String {
        let mut s = String::with_capacity(256);
        let mut push = |part: &str| {
            if !part.is_empty() {
                s.push_str(part);
                s.push(' ');
            }
        };
        let tag = self.tag.map(Label::text).unwrap_or_default();
        for part in [
            self.label_text(),
            self.help_text(),
            self.tooltip_text(),
            self.group_text(),
            self.section.label(),
            tag,
        ] {
            push(&part);
        }
        for key in [
            self.label,
            self.help,
            self.tooltip,
            self.group,
            self.section.label_key(),
        ] {
            if !key.is_empty() {
                push(crate::english(key));
            }
        }
        if let Some(tag) = self.tag {
            push(tag.english());
        }
        push(self.path);
        for k in self.keywords {
            push(k);
        }
        irori_services::search::fold(&s)
    }
}

pub(super) const fn app(
    path: &'static str,
    label: &'static str,
    section: FieldSection,
    group: &'static str,
    kind: FieldKind,
) -> FieldSpec {
    FieldSpec::new(path, label, section, group, kind, Scope::App)
}

pub(super) const fn game(
    path: &'static str,
    label: &'static str,
    section: FieldSection,
    group: &'static str,
    kind: FieldKind,
) -> FieldSpec {
    FieldSpec::new(path, label, section, group, kind, Scope::Shared)
}

pub(super) const fn game_only(
    path: &'static str,
    label: &'static str,
    section: FieldSection,
    group: &'static str,
    kind: FieldKind,
) -> FieldSpec {
    FieldSpec::new(path, label, section, group, kind, Scope::GameOnly)
}
