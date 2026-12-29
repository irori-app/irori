---
title: Keyboard shortcuts
seoTitle: 'Irori keyboard shortcuts'
description: 'Every keyboard shortcut in Irori: command palette, pages, refresh, sidebar, fullscreen, Big Screen, in-game overlay and random pick on Linux, Windows and macOS.'
summary: The command palette, page jumps, Big Screen, in-game overlay and the rest.
order: 3
updated: 2026-12-28
related: [getting-started, links-and-cli, faq]
---

On macOS, use <kbd>Cmd</kbd> wherever this page says <kbd>Ctrl</kbd>. Every action also has a
button, a menu entry and a line in the command palette.

## Everywhere

| Shortcut | Action |
| --- | --- |
| <kbd>Ctrl</kbd> <kbd>K</kbd> or <kbd>Ctrl</kbd> <kbd>P</kbd> | Open the command palette (games, Deals, News, Recomp, Mods, Wine prefixes/snapshots, GOG offline installers, settings subtabs, pinning, FPS overlay, Viewer mode) |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>K</kbd> | Open Quick Launcher |
| <kbd>Ctrl</kbd> <kbd>1</kbd> | Library |
| <kbd>Ctrl</kbd> <kbd>2</kbd> | Downloads |
| <kbd>Ctrl</kbd> <kbd>3</kbd> | Stores |
| <kbd>Ctrl</kbd> <kbd>4</kbd> | Wine manager |
| <kbd>Ctrl</kbd> <kbd>5</kbd> | Accounts / Stores Hub |
| <kbd>Ctrl</kbd> <kbd>6</kbd> | Stats |
| <kbd>Ctrl</kbd> <kbd>7</kbd> | Emulators |
| <kbd>Ctrl</kbd> <kbd>,</kbd> | Settings |
| <kbd>Alt</kbd> <kbd>1</kbd> to <kbd>Alt</kbd> <kbd>3</kbd> | Switch Library between Grid, List and Focus views |
| <kbd>Ctrl</kbd> <kbd>H</kbd> | Toggle hidden games in the Library |
| <kbd>Ctrl</kbd> <kbd>R</kbd> or <kbd>F5</kbd> | Refresh the library |
| <kbd>Ctrl</kbd> <kbd>B</kbd> | Show or hide the sidebar |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>B</kbd> | Big Screen |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> | In-game Quick Access overlay (Windows, windowed or borderless games) |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>G</kbd> | Pick a random game |
| <kbd>Alt</kbd> <kbd>←</kbd> and <kbd>Alt</kbd> <kbd>→</kbd> | Back and forward |
| <kbd>F11</kbd> | Fullscreen |
| <kbd>Ctrl</kbd> <kbd>Q</kbd> | Quit |

## macOS extras

| Shortcut | Action |
| --- | --- |
| <kbd>Cmd</kbd> <kbd>[</kbd> and <kbd>Cmd</kbd> <kbd>]</kbd> | Back and forward |
| <kbd>Ctrl</kbd> <kbd>Cmd</kbd> <kbd>F</kbd> | Fullscreen |

macOS also gets a native menu bar with the same commands.

## Big Screen and in-game overlay

Big Screen works with a controller and with the keyboard, so every screen is reachable with the
arrow keys, <kbd>Enter</kbd> and <kbd>Escape</kbd>.

| Key | Action |
| --- | --- |
| Arrow keys | Move |
| <kbd>Enter</kbd> | Open a game's details |
| <kbd>Space</kbd> | Play |
| <kbd>M</kbd> | Menu |
| <kbd>Esc</kbd> | Back, or leave Big Screen |

### In-game Quick Access overlay

- **Windows**: press <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> or **Back + Start** (`View + Menu`) on a controller in windowed or borderless games (in exclusive fullscreen, Irori may switch to Big Screen instead).
- **Linux**: press **Guide** or **Select + Start** (use **Select + Start** in Steam Game Mode). Quick Access opens over running games on X11, `wlr-layer-shell` Wayland compositors and integrated `gamescope -e` sessions; on GNOME Wayland and standard Gamescope it switches back to Big Screen.
- Inside Big Screen, press **Start** on a controller to open Quick Access, or press **Y** to open the floating on-screen keyboard. On desktop, use the D-pad, right stick (scroll) and **Y** (search) when Irori has focus and no game is running.
