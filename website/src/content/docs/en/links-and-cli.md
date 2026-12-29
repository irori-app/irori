---
title: irori:// links and the command line
seoTitle: 'Irori command line and irori:// links'
description: 'Start games and open pages with irori:// links, and use Irori from a terminal: list, install, uninstall, refresh, import from Heroic or Lutris, and launch options.'
summary: Links that open pages and games, and commands that work without a window.
order: 4
updated: 2026-12-28
related: [shortcuts, environment-variables, files-and-folders]
---

## Games are named runner/app

Commands and links name a game as `<runner>/<app>`: the store’s id and the game’s id in that
store. Store ids are `legendary` (Epic Games, `epic` works too), `gog`, `nile` (Amazon Games,
`amazon` works too), `zoom`, `itch`, `gamejolt`, `steam`, `xbox`, `psn`, `recomp`, `sideload` (games you
added), `emulation` and `launchers`. `irori list` waits for every store to finish loading before
printing your library with each game’s store and id.

## Commands without a window

These run in the terminal and exit; no window opens.

```text
irori accounts                                   which stores are logged in
irori import-heroic                              import Heroic accounts, installs and settings
irori import-lutris                              import Lutris games, categories and playtime (read-only)
irori import-bottles                             import the programs of every Bottles bottle (read-only)
irori import-faugus                              import Faugus Launcher's games (read-only)
irori import-playnite                            import Playnite's games, art and playtime (Windows, read-only)
irori import-steam-collections                   import Steam Favorites and collections into Irori
irori refresh                                    refresh every library
irori list [--installed]
irori list --json [--include-clients]            installed games as JSON, for other tools
irori displays [--json]                          list connected monitors
irori info <runner>/<app> [--platform P]
irori playtime <runner>/<app>
irori install <runner>/<app> [--path DIR] [--platform windows|linux]
irori uninstall <runner>/<app> [--keep-files]
irori sunshine-sync [--remove]                   bring Irori's games in Sunshine up to date, or take them out
irori steam-shortcuts [--remove] [<runner>/<app>...]   bring Irori's Steam shortcuts up to date, or take them out
```

`irori install` shows its progress in the terminal. <kbd>Ctrl</kbd> <kbd>C</kbd> stops it; run
the same command again to resume. `irori steam-shortcuts` needs Steam closed, touches only the
shortcuts Irori made and backs Steam's file up first. Hidden games are omitted from `irori list`,
`irori list --installed` and `irori list --json` (with or without `--include-clients`). Read-only
headless commands (`irori list`, `irori list --installed`, `irori list --json`, `irori displays`,
and `irori playtime` for non-GOG runners) skip the OS keyring so they never trigger a desktop unlock
prompt in scripts or locked sessions, while keeping PIN-protected hidden games sealed fail-closed.

## Installed games as JSON

`irori list --json` prints the games Irori installs and runs itself, for tools that work on a
game's files or Wine prefix (SCSKiller compiles their shader caches ahead of time with it).
By default, Steam's games, third-party launchers' games and the ROM library aren't listed: they
run through their own clients or emulators. Pass `--include-clients` (`irori list --json
--include-clients`) to also include installed Steam and third-party launcher games for desktop
launchers, search providers and widgets (their `wine` field is always `null`).

```json
{
  "version": 1,
  "games": [
    {
      "id": "legendary/Quail",
      "runner": "legendary",
      "appName": "Quail",
      "title": "Quail Quest",
      "platform": "windows",
      "installPath": "/home/me/Games/Irori/QuailQuest",
      "executable": "/home/me/Games/Irori/QuailQuest/Binaries/Quail.exe",
      "arguments": "-dx11",
      "launchCommand": ["/usr/bin/irori", "--launch", "legendary/Quail"],
      "wine": {
        "prefix": "/home/me/Games/Irori/Prefixes/Quail Quest",
        "kind": "proton",
        "name": "GE-Proton10-1",
        "buildPath": "/home/me/.local/share/Steam/compatibilitytools.d/GE-Proton10-1",
        "bin": "/home/me/.local/share/Steam/compatibilitytools.d/GE-Proton10-1/proton",
        "umu": true,
        "environment": [["DXVK_ASYNC", "1"]]
      },
      "icon": "/home/me/.local/share/irori/icons/legendary-Quail.png",
      "cover": "/home/me/.cache/irori/images/orig/f8ebf6e202ed59a990ae6254"
    }
  ]
}
```

`wine` is `null` for a game that runs natively or through its own client. `prefix` is what Irori
passes as `WINEPREFIX`, or as `STEAM_COMPAT_DATA_PATH` for Proton, whose `drive_c` is then in
`pfx/`. `kind` is `wine`, `proton`, `crossover` or `toolkit`. `icon` and `cover` are optional
absolute paths to existing local image files on disk (omitted when Irori has no local file; no
network requests are made). `icon` prefers Irori's generated shortcut icon, then the game's icon
or program icon, then square or cover art. Within a `version`, fields are only ever added, so
ignore the ones you don't know. A game Irori starts gets `IRORI_GAME_ID=<runner>/<app>` in its
environment, the same id as `id`.

## Options for the app

| Option | Effect |
| --- | --- |
| `-l`, `--launch <runner>/<app>` | Start a game. A game that isn’t installed shows its install options instead |
| `--big-screen`, `--big-picture`, `--console` | Open in Big Screen |
| `--minimized`, `--tray` | Start hidden in the tray |
| `--wait` | With `--launch` or `--big-screen` / `--big-picture`, stay until the game (or Big Screen) ends; ending the command first stops the game |
| `--save-clip` | Ask the running Irori to save a clip of the replay buffer; never starts Irori |
| `--screenshot` | Ask the running Irori to take a screenshot of the running game; never starts Irori |
| `-V`, `--version` | Print the version |
| `-h`, `--help` | Print help |

Only one Irori runs per config folder. Starting it again hands the arguments to the running Irori,
so `irori --launch gog/<app>` from a shortcut starts the game in the window you already have.
`--save-clip` and `--screenshot` are meant for a key binding in your compositor's
configuration, and exit with status 1 when no Irori is running.

## irori:// links

| Link | Opens |
| --- | --- |
| `irori://launch/<runner>/<app>` | Starts the game, after asking |
| `irori://game/<runner>/<app>`, `irori://open/<runner>/<app>` | The game’s page |
| `irori://library`, `downloads`, `updates`, `accounts`, `stores`, `stats`, `wine`, `emulators` | That page |
| `irori://bigscreen`, `irori://bigpicture` | Big Screen |
| `irori://settings/<section>` | A section of Settings |
| `irori://lutris/<slug>` | The Lutris script installer for that lutris.net game |
| `heroic://launch/...` | Heroic’s launch links work too |

Any web page or program can open a link, so `irori://launch` always asks before it starts a game.
`--launch` from the command line doesn’t ask. Lutris’s own `lutris:<slug>` is accepted as an
argument too.

The packages register the `irori://` handler for you: the desktop entry on Linux, the app bundle
on macOS and the installer on Windows.
