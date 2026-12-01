---
title: One library for every game you own
seoTitle: 'Unified game library for Epic, GOG, Steam and more'
description: 'Irori puts Epic Games, GOG, Amazon, ZOOM, itch.io, Steam, ROMs and PC recompilations in one fast library, with hybrid collections and grouped copies.'
tag: Library
summary: Every store, your ROMs, PC recompilations and added games in one grid that stays smooth at thousands of covers.
icon: library
screen: library
order: 1
updated: 2026-12-01
related: [stores, emulators, recomp]
highlights:
  - title: Capsule collection tabs
    body: Switch between All, Installed and custom collections with 64 icons, 14 colors and sidebar pinning.
  - title: Hybrid By tag collections
    body: Mix automatic rules (store, tags, play status, mode, HLTB length) with manual picks in one collection.
  - title: One entry per game
    body: A game you own on several stores stays grouped as one card that launches the installed copy.
  - title: Removable filter chips
    body: Narrow by store, genre, game mode or age rating, clear any chip in one click, or let Surprise me pick.
  - title: Display popover
    body: Switch between Grid, List and Focus views, adjust cover size, badges and captions from one compact popover.
  - title: Many games at once
    body: Pick several games to install, uninstall, hide, categorize or add to Steam in one go.
---

## Everything in one place

Irori gathers your **Epic Games**, **GOG**, **Amazon Games**, **ZOOM Platform** and **itch.io**
libraries, your **Steam** games, your emulated ROMs, installed **PC recompilations** and anything you add yourself into one
library. Games from Battle.net, the EA app, Ubisoft Connect and the Rockstar Games Launcher join
it too, once you set those launchers up. On Linux your Microsoft Store and PC Game Pass games join
it once you sign in, and on Windows so do the games the Xbox app installed.

Each game keeps one page with its playtime, last session, settings, art and logs, whichever store
it came from.

## One entry per game

A game you own on more than one store shows up once with a grouped copy badge. It plays the installed copy, its page
switches between the Steam, Epic Games or GOG copies, and each copy keeps its own playtime and
achievements. Irori matches copies by title only across different stores, and you can combine or
separate copies yourself, or turn the grouping off.

## Compact header, filters and Surprise me

Search is fuzzy, so "moth carto" finds *The Moth Cartographer*, and you can start typing anywhere
in the grid or the list. The compact capsule bar holds your top collection tabs (**All**, **Installed** and your custom tabs), while **Sort**, **Filters**, **Surprise me**, view switching (**Grid**, **List**, **Focus**) and the **Display** popover sit in one clean row underneath. Active filters appear as removable chips so you can clear any constraint in one click, and
<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>G</kbd> or **Surprise me** picks a random game when you can’t choose.

If you enable **Continue playing** at the top of the library, up to five recently played games sit in proportional horizontal cards with one-click Play buttons.

The command palette (<kbd>Ctrl</kbd> <kbd>K</kbd>, <kbd>Cmd</kbd> <kbd>K</kbd> on a Mac) goes
further: it finds games and actions, so you can play, install, jump to OptiScaler or MangoHud, or open any setting without touching
the mouse.

## Collections that fill themselves

Collections can hold manual picks, automatic rules or both through hybrid **By tag** collections. Rules match store,
tags, game mode, play status, age rating, installed state, playtime, last played, HowLongToBeat length,
system, another collection or a search, with exclusion rows when you want to leave games
out. Pick from 64 icons and 14 colors (plus a full color wheel), pin collections to the sidebar or header tabs, and every pinned collection gets its own shelf on Big Picture’s horizontal collection rail. Collections travel with backups and sync.

## Many games at once

<kbd>Ctrl</kbd>-click, <kbd>Shift</kbd>-click or <kbd>Ctrl</kbd> <kbd>A</kbd> picks several games,
then install, uninstall, hide, categorize or add them to Steam together. <kbd>Delete</kbd>
removes added games and ROMs from the library: ROM files are never deleted, and an added game’s
files only when you ask.

## Game modes and age ratings

Games know how they are played: single player, co-op, split screen and local, online and MMO,
from Steam, GOG and PCGamingWiki. Filter or group by them, search with `mode:coop`, and correct a
game’s modes yourself when the data is wrong.

Age ratings (ESRB, PEGI, USK, CERO, ClassInd, GRAC, ACB and more) show on each game’s page in
your region’s board, with their content descriptors, and a library filter keeps to games suitable
at an age you pick. Ratings come from the stores’ own data; Steam and GOG ratings are learned
when you open a game’s page, and unrated games are left out unless you include them.

## Your own games, your own art

Add any program as a game: a native app, a Windows game run through Wine, or a browser game, or
drop its program, shortcut or folder onto the library. Added games keep their own description,
developer, release date and genres, and you can change the title or the art of any game in the
library. With your own free Twitch application, IGDB fills in the descriptions, genres, release
dates and screenshots that store pages leave out, added games and ROMs above all, and adds its
covers and artworks to the art picker. It is off by default, and a game is looked up only when
you open it. VNDB does the same for visual novels without an account: descriptions without
spoilers, release dates, developers, screenshots and covers, never a picture its users flag as
explicit. Libraries from Heroic, Lutris, Bottles and Faugus Launcher import in one click, and on
Windows so does Playnite’s.

## Your colours, your size

On KDE Plasma, COSMIC and Omarchy Irori follows your desktop’s theme; elsewhere it takes the
system’s accent colour. Turn it on, and it follows the colours pywal, wallust or matugen take from
your wallpaper. An `appearance.json` in the config folder lays your own colours over any theme,
applied as you save it. <kbd>Ctrl</kbd> and <kbd>+</kbd>, <kbd>−</kbd> or <kbd>0</kbd> change the
interface size, on top of the text size Linux or Windows asks for.

## Built for big libraries

Every long list in Irori is virtualized, so only the covers on screen exist at any moment. Cover
art is decoded once into thumbnails on disk and held in a bounded GPU cache, and filtered and
sorted lists are rebuilt only when the library changes, so scrolling through thousands of games
stays smooth and memory stays flat.
