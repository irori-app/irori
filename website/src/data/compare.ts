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
    cells: { irori: { v: 'yes' }, heroic: { v: 'yes' }, playnite: { v: 'no' }, lutris: { v: 'yes' } },
  },
  {
    feature: 'macOS',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Wine, CrossOver, Game Porting Toolkit' },
      heroic: { v: 'yes', note: 'macOS 14 or newer' },
      playnite: { v: 'no' },
      lutris: { v: 'no' },
    },
  },
  {
    feature: 'Windows',
    home: true,
    cells: { irori: { v: 'yes' }, heroic: { v: 'yes' }, playnite: { v: 'yes' }, lutris: { v: 'no' } },
  },
  {
    feature: 'Built with',
    cells: {
      irori: { v: 'info', note: 'Rust and GPUI, native' },
      heroic: { v: 'info', note: 'Electron' },
      playnite: { v: 'info', note: 'C# and WPF' },
      lutris: { v: 'info', note: 'Python and GTK' },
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
    },
  },
  {
    feature: 'itch.io',
    cells: { irori: { v: 'yes', note: 'Enabled by default, playtime sync' }, heroic: { v: 'no' }, playnite: { v: 'yes' }, lutris: { v: 'yes' } },
  },
  {
    feature: 'Built-in PC Mod Store',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Thunderstore, GameBanana and Nexus Mods, FOMOD, profiles and visual config editor' },
      heroic: { v: 'no', note: 'External mod managers' },
      playnite: { v: 'no', note: 'External mod managers; link-only community extensions' },
      lutris: { v: 'no', note: 'External mod managers in Wine' },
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
    },
  },
  {
    feature: 'Wine and Proton manager',
    cells: {
      irori: { v: 'yes', note: 'Linux and macOS, Steam linking and rollback' },
      heroic: { v: 'yes' },
      playnite: { v: 'no', note: 'Windows only' },
      lutris: { v: 'yes' },
    },
  },
  {
    feature: 'Emulators',
    home: true,
    cells: {
      irori: { v: 'yes', note: '31 platforms, managed and Flathub installs, BIOS folders' },
      heroic: { v: 'no' },
      playnite: { v: 'yes' },
      lutris: { v: 'yes', note: 'As runners' },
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
    },
  },
  {
    feature: 'OptiScaler, ReShade and RenoDX HDR',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Per-game bento UI with upscaler swap, frame gen, FakeNVAPI and clean removal' },
      heroic: { v: 'no' },
      playnite: { v: 'no' },
      lutris: { v: 'no' },
    },
  },
  {
    feature: 'PC Recompilations (Recomp)',
    home: true,
    cells: {
      irori: { v: 'yes', note: '1,700+ RecompLauncher ports with SHA-256 GitHub installs and BYOD' },
      heroic: { v: 'no' },
      playnite: { v: 'no' },
      lutris: { v: 'partial', note: 'Selected community scripts' },
    },
  },
  {
    feature: 'Deals and Free to claim',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'Official Free to claim shelf, 14 stores, historical lows, GG.deals and ProtonDB' },
      heroic: { v: 'yes', note: 'Built-in discounts page' },
      playnite: { v: 'partial', note: 'Through community extensions' },
      lutris: { v: 'no' },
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
    },
  },
  {
    feature: 'Direct HTTPS and BitTorrent downloads',
    home: true,
    cells: {
      irori: { v: 'yes', note: 'HTTP/HTTPS, .torrent and magnet (zero seeding) with auto-extract' },
      heroic: { v: 'no' },
      playnite: { v: 'no' },
      lutris: { v: 'no' },
    },
  },
  {
    feature: 'Controller interface',
    cells: {
      irori: { v: 'yes', note: 'Big Picture, unified Controller Hub and 60 Hz hardware tester' },
      heroic: { v: 'partial', note: 'Controller navigation' },
      playnite: { v: 'yes', note: 'Fullscreen mode' },
      lutris: { v: 'no' },
    },
  },
  {
    feature: 'Licence',
    home: true,
    cells: {
      irori: { v: 'info', note: 'GPL-3.0' },
      heroic: { v: 'info', note: 'GPL-3.0' },
      playnite: { v: 'info', note: 'MIT' },
      lutris: { v: 'info', note: 'GPL-3.0' },
    },
  },
]
