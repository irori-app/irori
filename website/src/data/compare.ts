/**
 * The comparison table on `/compare/` and, in part, on the home page. Each cell
 * is a verdict and a short note. Facts about other launchers come from their own
 * README or documentation; keep it that way, and date the check in the dictionary.
 */

export type Verdict = 'yes' | 'no' | 'partial' | 'info'
export interface Cell {
  v: Verdict
  note?: string
}

export const RIVALS = [
  { id: 'irori', name: 'Irori' },
  { id: 'heroic', name: 'Heroic' },
  { id: 'playnite', name: 'Playnite' },
  { id: 'lutris', name: 'Lutris' },
  { id: 'launchbox', name: 'LaunchBox' },
  { id: 'openboxgl', name: 'OpenBoxGL' },
] as const

export type RivalId = (typeof RIVALS)[number]['id']

export interface Row {
  feature: string
  /** Shown in the home page's short table too. */
  home?: boolean
  cells: Record<RivalId, Cell>
}

export const ROWS: Row[] = [
  {
    feature: 'Linux',
    home: true,
    cells: {
      irori: { v: 'yes' },
      heroic: { v: 'yes' },
      playnite: { v: 'no' },
      lutris: { v: 'yes' },
      launchbox: { v: 'partial', note: 'Native Linux beta planned Jan 2027, 1.0 Q2 2027 (separate license)' },
      openboxgl: { v: 'yes', note: 'AppImage and Flatpak, x86_64 and arm64' },
    },
  },
  {
    feature: 'macOS',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Wine, CrossOver, Sikarugir, DXMT, GPTK and Windows Steam bottles' },
      heroic: { v: 'yes', note: 'macOS 14 or newer' },
      playnite: { v: 'no' },
      lutris: { v: 'no' },
      launchbox: { v: 'no' },
      openboxgl: { v: 'yes', note: 'macOS 11 or newer, universal app' },
    },
  },
  {
    feature: 'Windows',
    home: true,
    cells: {
      irori: { v: 'yes' },
      heroic: { v: 'yes' },
      playnite: { v: 'yes' },
      lutris: { v: 'no' },
      launchbox: { v: 'yes' },
      openboxgl: { v: 'yes', note: 'Windows 10 and 11, x64 and arm64' },
    },
  },
  {
    feature: 'Built with',
    cells: {
      irori: { v: 'info', note: 'Rust and GPUI, native' },
      heroic: { v: 'info', note: 'Electron' },
      playnite: { v: 'info', note: 'C# and WPF' },
      lutris: { v: 'info', note: 'Python and GTK' },
      launchbox: { v: 'info', note: 'C# and .NET on Windows; native Linux app announced for 2027' },
      openboxgl: { v: 'info', note: 'Rust server with WebKitGTK, WebView2 or WKWebView UI' },
    },
  },
  {
    feature: 'Epic Games and GOG downloads without helper tools',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Protocols built in, in Rust' },
      heroic: { v: 'no', note: 'Runs legendary and gogdl' },
      playnite: { v: 'no', note: 'Through the stores’ own clients' },
      lutris: { v: 'partial', note: 'GOG directly; Epic through its launcher in Wine' },
      launchbox: { v: 'no', note: 'Imports storefronts; relies on store clients (Linux storefront integration planned)' },
      openboxgl: { v: 'no', note: 'Imports installed games via Heroic, Lutris or Windows store clients' },
    },
  },
  {
    feature: 'Cloud saves',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Epic Games and GOG' },
      heroic: { v: 'yes', note: 'Epic Games and GOG' },
      playnite: { v: 'no', note: 'Left to the store clients' },
      lutris: { v: 'partial', note: 'GOG only' },
      launchbox: { v: 'partial', note: 'Left to store clients on Windows; cross-machine save sync on Linux roadmap' },
      openboxgl: { v: 'partial', note: 'Local Save Vault snapshots, Ludusavi/Hoard hooks and optional folder sync' },
    },
  },
  {
    feature: 'itch.io',
    cells: {
      irori: { v: 'yes', note: 'Enabled by default, playtime sync' },
      heroic: { v: 'no' },
      playnite: { v: 'yes' },
      lutris: { v: 'yes' },
      launchbox: { v: 'no', note: 'Manual executable or folder import only' },
      openboxgl: { v: 'no', note: 'Manual executable or folder import only' },
    },
  },
  {
    feature: 'Built-in PC Mod Store',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Thunderstore, GameBanana, Nexus Mods and Steam Workshop, FOMOD, drag-and-drop load order, profiles and visual config editor' },
      heroic: { v: 'no', note: 'External mod managers' },
      playnite: { v: 'no', note: 'External mod managers; link-only community extensions' },
      lutris: { v: 'no', note: 'External mod managers in Wine' },
      launchbox: { v: 'no', note: 'External mod managers' },
      openboxgl: { v: 'no', note: 'External mod managers' },
    },
  },
  {
    feature: 'First-launch prep & Windows installer detection',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Prefetch dependencies, PE redist detection, offline Run Installer and auto exe picker' },
      heroic: { v: 'partial', note: 'Run Installer First in prefix; select game executable and winetricks manually' },
      playnite: { v: 'no', note: 'Windows only; store clients and installers run outside Playnite' },
      lutris: { v: 'partial', note: 'Community install scripts or setup .exe with manual executable selection' },
      launchbox: { v: 'partial', note: 'Windows only today; automated Proton and prefix setup announced for Linux' },
      openboxgl: { v: 'no', note: 'Launches existing executables, Proton/Wine runners or Heroic/Lutris installs' },
    },
  },
  {
    feature: 'Wine and Proton manager',
    cells: {
      irori: { v: 'yes', note: 'Linux and macOS (Sikarugir, DXMT), Winetricks profiles, Steam linking and rollback' },
      heroic: { v: 'yes' },
      playnite: { v: 'no', note: 'Windows only' },
      lutris: { v: 'yes' },
      launchbox: { v: 'partial', note: 'Automated Proton and prefix setup announced for Linux 2027' },
      openboxgl: { v: 'partial', note: 'Discovers Proton runtimes and custom Wine prefixes on Linux' },
    },
  },
  {
    feature: 'Emulators',
    home: true,
    cells: {
      irori: { v: 'yes', note: '67 platforms (Xbox 360, Switch 2, Saturn, Amiga, C64, eXo), 34 emulators with 1-click updates and rollback, RomM, CHD v5/RVZ and BIOS folders' },
      heroic: { v: 'no' },
      playnite: { v: 'yes' },
      lutris: { v: 'yes', note: 'As runners' },
      launchbox: { v: 'yes', note: '150+ platforms, automatic emulator downloads and LaunchBox Games DB' },
      openboxgl: { v: 'yes', note: '44 YAML emulator definitions, Flathub installs and LaunchBox Games DB' },
    },
  },
  {
    feature: 'Built-in MangoHud editor',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Split Studio live preview, presets, frame pacing and one-click install' },
      heroic: { v: 'partial', note: 'Toggle on/off; uses external config or GOverlay' },
      playnite: { v: 'no', note: 'Windows only' },
      lutris: { v: 'partial', note: 'Toggle on/off; uses external config or GOverlay' },
      launchbox: { v: 'no' },
      openboxgl: { v: 'partial', note: 'Toggle on/off on Linux (MANGOHUD=1); uses external config' },
    },
  },
  {
    feature: 'OptiScaler, ReShade and RenoDX HDR',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Dedicated OptiScaler and Frame gen tabs (LSFG-VK/MAKO/AFMF/Smooth Motion), ReShade, Hex Patcher and 1-click RenoDX' },
      heroic: { v: 'no' },
      playnite: { v: 'no' },
      lutris: { v: 'no' },
      launchbox: { v: 'no' },
      openboxgl: { v: 'no' },
    },
  },
  {
    feature: 'PC Recompilations (Recomp)',
    home: true,
    cells: {
      irori: { v: 'yes', note: '2,200+ RecompLauncher ports with SHA-256 GitHub installs, Ready in your library and BYOD' },
      heroic: { v: 'no' },
      playnite: { v: 'no' },
      lutris: { v: 'partial', note: 'Selected community scripts' },
      launchbox: { v: 'no' },
      openboxgl: { v: 'no' },
    },
  },
  {
    feature: 'Deals and Free to claim',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Official IsThereAnyDeal stores across 12 regions, Free to claim, Wishlist, Bundles, price history charts and ProtonDB' },
      heroic: { v: 'yes', note: 'Built-in discounts page' },
      playnite: { v: 'partial', note: 'Through community extensions' },
      lutris: { v: 'no' },
      launchbox: { v: 'no' },
      openboxgl: { v: 'partial', note: 'Opt-in Deal Radar watchlist for Steam prices only' },
    },
  },
  {
    feature: 'Built-in News and RSS reader',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Patch notes, pure-Rust RSS Reader Mode, Releases calendar and inline YouTube' },
      heroic: { v: 'no' },
      playnite: { v: 'partial', note: 'Through community extensions' },
      lutris: { v: 'no' },
      launchbox: { v: 'no' },
      openboxgl: { v: 'no' },
    },
  },
  {
    feature: 'Direct HTTPS and BitTorrent downloads',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'HTTP/HTTPS, .torrent, magnet (zero seeding) and optional Cloud Debrid (Real-Debrid, TorBox, AllDebrid) with auto-extract' },
      heroic: { v: 'no' },
      playnite: { v: 'no' },
      lutris: { v: 'no' },
      launchbox: { v: 'no' },
      openboxgl: { v: 'no' },
    },
  },
  {
    feature: 'Controller interface',
    cells: {
      irori: { v: 'yes', note: 'Big Picture console shell + Perf Studio + Guide button launch, standalone Wayland session, Controller Studio and 60 Hz tester' },
      heroic: { v: 'partial', note: 'Controller navigation' },
      playnite: { v: 'yes', note: 'Fullscreen mode' },
      lutris: { v: 'no' },
      launchbox: { v: 'yes', note: 'Big Box on Windows (paid Premium); Controller Mode on Linux' },
      openboxgl: { v: 'yes', note: 'Big Box mode with Stage, Hybrid, CoverFlow and Steam Game Mode' },
    },
  },
  {
    feature: 'License',
    home: true,
    cells: {
      irori: { v: 'info', note: 'GPL-3.0' },
      heroic: { v: 'info', note: 'GPL-3.0' },
      playnite: { v: 'info', note: 'MIT' },
      lutris: { v: 'info', note: 'GPL-3.0' },
      launchbox: { v: 'info', note: 'Proprietary (free Windows tier; paid Premium and separate Linux license)' },
      openboxgl: { v: 'info', note: 'AGPL-3.0' },
    },
  },
]
