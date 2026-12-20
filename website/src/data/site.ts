/** Facts the whole site shares. Every number here comes from the README or the docs. */

export const SITE = 'https://irori.app'
export const REPO = 'https://github.com/irori-app/irori'
export const REPO_API = 'https://api.github.com/repos/irori-app/irori'
/** Irori's account on X. */
export const X_HANDLE = '@irorilauncher'
export const X_ACCOUNT = 'https://x.com/irorilauncher'
/** Permanent invite to the Irori community server on Discord. */
export const DISCORD = 'https://discord.gg/SxqY7ExZxY'
/** Irori's AlternativeTo listing; the query string is the one their badge code uses. */
export const ALTERNATIVETO = 'https://alternativeto.net/software/irori/about/?utm_source=badge&utm_medium=referral'
/** Where people can fund Irori; the same accounts as `.github/FUNDING.yml`. Labels are in the dictionaries (`footer`). */
export const SPONSORS = {
  github: 'https://github.com/sponsors/countradooku',
  kofi: 'https://ko-fi.com/radudiaconu',
  buyMeACoffee: 'https://buymeacoffee.com/radooku',
} as const

/** Measured performance figures highlighted on the home page (1.6.5 Wayland compare.py baseline; Heroic 2.22.4 empty-profile baseline). */
export const MEASURED = {
  memoryMiB: 112,
  idleCpu: 0.0,
  languages: 19,
  heroicMiB: 478,
  heroicProcesses: 7,
}

/** Screenshots under `/screenshots`; titles and captions are in the dictionaries (`screens`). */
export const SCREENS = {
  library: { light: true },
  game: { light: true },
  'game-kiln': { light: false },
  downloads: { light: true },
  recomp: { light: true },
  news: { light: true },
  deals: { light: true },
  mangohud: { light: true },
  optiscaler: { light: false },
  emulators: { light: true },
  stats: { light: true },
  'library-list': { light: false },
  wine: { light: true },
  bigpicture: { light: false },
  'bigpicture-osk': { light: false },
  accounts: { light: true },
  'settings-appearance': { light: true },
  mods: { light: true },
  controller: { light: true },
} as const satisfies Record<string, { light: boolean }>

export type ScreenId = keyof typeof SCREENS

/**
 * Big Picture on the home page's handheld, in /screenshots/bigpicture/: one built-in theme each,
 * in the layout it comes with. `accent` is the screen's most telling colour (the light behind
 * the device); names of themes and layouts are in the dictionaries.
 */
export const BIG_PICTURE_SHOTS = [
  { stem: 'irori-carousel', theme: 'irori', layout: 'carousel', accent: '#ff7a3d' },
  { stem: 'hearth-spotlight', theme: 'hearth', layout: 'spotlight', accent: '#5a9be0' },
  { stem: 'noir-cinema', theme: 'noir', layout: 'cinema', accent: '#d4b87a' },
  { stem: 'moss-wall', theme: 'moss', layout: 'wall', accent: '#8fb86a' },
  { stem: 'handheld-compact', theme: 'handheld', layout: 'compact', accent: '#e8b23c' },
  { stem: 'glacier-shelves', theme: 'glacier', layout: 'shelves', accent: '#a7c8ff' },
  { stem: 'neon-arcade-carousel', theme: 'neonArcade', layout: 'carousel', accent: '#e040fb' },
] as const

export const STORES = [
  { id: 'epic', name: 'Epic Games', feature: 'stores' },
  { id: 'gog', name: 'GOG', feature: 'stores' },
  { id: 'amazon', name: 'Amazon Games', feature: 'stores' },
  { id: 'zoom', name: 'ZOOM Platform', feature: 'stores' },
  { id: 'itch', name: 'itch.io', feature: 'stores' },
  { id: 'steam', name: 'Steam', feature: 'stores' },
  { id: 'battlenet', name: 'Battle.net', feature: 'stores' },
  { id: 'ea', name: 'EA app', feature: 'stores' },
  { id: 'ubisoft', name: 'Ubisoft Connect', feature: 'stores' },
  { id: 'rockstar', name: 'Rockstar Games Launcher', feature: 'stores' },
  { id: 'xbox', name: 'Microsoft Store', feature: 'stores' },
  { id: 'psn', name: 'PlayStation Network', feature: 'stores' },
  { id: 'romm', name: 'RomM', feature: 'stores' },
  { id: 'gamejolt', name: 'Game Jolt', feature: 'stores' },
  { id: 'recomp', name: 'PC Recomps', feature: 'recomp' },
  { id: 'emulators', name: '67 Consoles', feature: 'emulators' },
] as const

/** Systems as Irori badges them in the library. */
export const SYSTEMS = [
  'NES',
  'SNES',
  'N64',
  'GB',
  'GBC',
  'GBA',
  'NDS',
  '3DS',
  'GC',
  'Wii',
  'Wii U',
  'Switch',
  'Switch 2',
  'Virtual Boy',
  'Pokémon mini',
  'PS1',
  'PS2',
  'PS3',
  'PS4',
  'PS5',
  'PSP',
  'PS Vita',
  'Xbox',
  'Xbox 360',
  'Master System',
  'Genesis',
  'Game Gear',
  'Sega CD',
  '32X',
  'SG-1000',
  'Saturn',
  'Dreamcast',
  'NAOMI',
  'PCE',
  'PCE CD',
  'PC-FX',
  '3DO',
  'CD-i',
  'Neo Geo CD',
  'Atari 2600',
  'Atari 5200',
  'Atari 7800',
  'Atari 800',
  'Atari ST',
  'Lynx',
  'Jaguar',
  'WonderSwan',
  'NGP',
  'MSX',
  'ColecoVision',
  'Intellivision',
  'Odyssey 2',
  'Vectrex',
  'ZX Spectrum',
  'Amstrad CPC',
  'Amiga',
  'C64',
  'X68000',
  'DOS',
  'Win3x',
  'Win9x',
  'Apple IIGS',
  'ScummVM',
  'DREAMM',
  'IF',
  'DOOM',
  'Arcade',
]

export type Platform = 'linux' | 'macos' | 'windows'

export type InstallOptionId =
  | 'quick'
  | 'debian'
  | 'fedora'
  | 'opensuse'
  | 'flatpak'
  | 'arch'
  | 'appimage'
  | 'nixos'
  | 'homebrew'
  | 'dmg'
  | 'installer'
  | 'portable'
  | 'scoop'

/** Install commands per system. Labels and notes are in the dictionaries (`download.options`). */
export const INSTALL: Record<Platform, { id: InstallOptionId; commands: string[] }[]> = {
  linux: [
    {
      id: 'quick',
      commands: [
        'curl -fsSL https://packages.irori.app/install.sh | sh',
        'curl -fsSL https://packages.irori.app/install.sh | sh -s -- --user',
      ],
    },
    {
      id: 'appimage',
      commands: ['chmod +x Irori-*-x86_64.AppImage && ./Irori-*-x86_64.AppImage'],
    },
    {
      id: 'flatpak',
      commands: [
        [
          'flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo',
          'flatpak install --user flathub org.freedesktop.Platform.Compat.i386//26.08',
          'flatpak install --user ./Irori-*-linux.flatpak',
        ].join('\n'),
      ],
    },
    {
      id: 'debian',
      commands: [
        [
          'sudo apt install -y curl',
          'curl -fsSL https://packages.irori.app/irori.gpg | sudo tee /usr/share/keyrings/irori.gpg > /dev/null',
          'curl -fsSL https://packages.irori.app/irori.list | sudo tee /etc/apt/sources.list.d/irori.list',
          'sudo apt update && sudo apt install irori',
        ].join('\n'),
      ],
    },
    {
      id: 'fedora',
      commands: [
        [
          'sudo curl -fsSLo /etc/yum.repos.d/irori.repo https://packages.irori.app/irori.repo',
          'sudo dnf install irori',
        ].join('\n'),
      ],
    },
    {
      id: 'opensuse',
      commands: [
        [
          'sudo rpm --import https://packages.irori.app/irori.asc',
          'sudo curl -fsSLo /etc/zypp/repos.d/irori.repo https://packages.irori.app/irori.repo',
          'sudo zypper refresh && sudo zypper install irori',
        ].join('\n'),
      ],
    },
    {
      id: 'arch',
      commands: [
        [
          'curl -fsSLo /tmp/irori.asc https://packages.irori.app/irori.asc',
          'sudo pacman-key --add /tmp/irori.asc && sudo pacman-key --lsign-key 6DD7B72703FE3BD5C719F4CE6FE681AB798DF656',
          "grep -Eq '^[[:space:]]*\\[irori\\][[:space:]]*$' /etc/pacman.conf || printf '\\n[irori]\\nServer = https://packages.irori.app/arch/$arch\\n' | sudo tee -a /etc/pacman.conf",
          'sudo pacman -Syu --needed irori irori-sign-in',
        ].join('\n'),
      ],
    },
    {
      id: 'nixos',
      commands: ['nix run github:irori-app/irori'],
    },
  ],
  macos: [
    { id: 'homebrew', commands: ['brew install --cask irori-app/tap/irori'] },
    { id: 'dmg', commands: [] },
  ],
  windows: [
    { id: 'scoop', commands: ['scoop bucket add irori https://github.com/irori-app/scoop-bucket', 'scoop install irori'] },
    { id: 'installer', commands: [] },
    { id: 'portable', commands: [] },
  ],
}
