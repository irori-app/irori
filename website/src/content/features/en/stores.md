---
title: Twelve stores, deals, news and Recomp in one hub
seoTitle: 'Epic Games, GOG, Amazon, ZOOM, itch.io, Steam and Deals in one launcher'
description: 'Irori speaks Epic, GOG and Amazon protocols in Rust, connects Steam, ZOOM, itch.io and Game Pass, and adds Deals, News and Recomp under one Stores bar.'
tag: Stores
summary: Native Rust store protocols, multi-account cards, Deals with free claims, News and PC Recompilations in one hub.
icon: store
screen: accounts
order: 2
updated: 2026-12-01
related: [library, news, recomp]
highlights:
  - title: No helper tools
    body: Epic, GOG and Amazon protocols are Rust ports of legendary, gogdl and nile, built into Irori.
  - title: Several accounts per store
    body: Epic Games, GOG, Amazon Games, ZOOM Platform and itch.io each take more than one account, with Disconnect all when needed.
  - title: Built-in Deals and free claims
    body: Track direct free claims, regional historical lows, hide-owned filters, GG.deals pricing and ProtonDB badges.
  - title: Cloud saves
    body: Epic Games and GOG saves sync before and after you play, and Irori asks when both copies changed.
  - title: Steam, with or without a sign-in
    body: Installed games from Steam’s own files, the whole library from the running client or an account.
  - title: PC Game Pass on Linux
    body: Your Microsoft Store games and every PC Game Pass game, installed and played by Irori itself.
---

## Built in, not bolted on

Most launchers for Epic Games, GOG and Amazon Games run separate command-line tools behind the
scenes. Irori doesn’t. Its store protocols are Rust ports of the parts of legendary, gogdl and
nile that it needs, compiled into the launcher, so downloads, updates and cloud saves need no
external store tools to download, update or break.

| Store | What Irori does |
| --- | --- |
| Epic Games | Library, install, update, repair, move and import, cloud saves, the EOS overlay |
| GOG | Library, install and import, native Linux installers, cloud saves, achievements and playtime, private branches, REDmod |
| Amazon Games | Library, install, update and repair from Amazon’s signed manifests |
| ZOOM Platform | Library and installs, turned on in Settings |
| itch.io | Log in with an API key, then install, update and play what you own; turned on in Settings |
| Steam | Installed games with no sign-in; the whole library from the running client or an account; the Proton version per game on Linux |
| Battle.net, EA app, Ubisoft Connect, Rockstar Games Launcher | Set up once in a Wine prefix of their own; their games join the library |
| Microsoft Store and PC Game Pass | On Linux, library, install, update and play through the Nexus Runtime; on Windows, the Xbox app’s games listed and started; an Xbox account adds playtime and achievements on every system |

## Several accounts per store

Epic Games, GOG, Amazon Games, ZOOM Platform and itch.io each take several accounts, shown in
one library. A game installed with one account belongs to it: updates, repairs, cloud saves and
launches use that account. When several of your accounts own a game, the install sheet asks
which one installs it.

## Signing in, Deals and browsing stores

The unified **Stores** header groups four capsule tabs: **Stores** (your connected accounts, **Sync all** and **Disconnect all**), **Deals**, **News** and **Recomp**.

Store logins open in Irori’s sign-in window, a small helper program, and finish on their own:
Irori never needs anything copied. On Linux the window uses WebKitGTK; without it, the page
opens in your browser and Irori watches the clipboard for the code. Logins are stored encrypted,
with the key in your system keyring.

Clicking **Open store** on any store card, a game’s **Store page** link, or **Claim** in Deals opens directly in your system’s default browser so your normal logins, payment methods and extensions work as expected.

## Deals and Free to claim

The **Deals** tab surfaces direct **Free to claim** giveaways (filtering out lottery or raffle links) alongside regional discounts and historical lows. Filter by official stores or keyshops, hide games you already own, switch currencies, connect GG.deals prices and check ProtonDB ratings before you buy. Deals asks before enabling network lookups on first open.

## Steam

Your installed Steam games are read from Steam’s own files, with Steam’s own art, and need no
login. To list every game you own without signing in, Irori can read the library once from the
running Steam client: it explains first, asks before restarting Steam and, unless you keep it
on, closes that access again after reading, because while it is open any program on the computer
could control Steam. Or log in (a QR code for the Steam Mobile app, or your password with Steam
Guard) to add every game you own and your Steam Family’s games, and to see your friends, message
them and join a game when Steam reports a lobby or server to join. Games you hid in Steam are
hidden in Irori too.

Your Steam and Xbox friends share one Friends window: who is online and what they play, read only
while the window is open. Discord, Epic Games and GOG let no other program read your friends, and
the window says so.

Play hands the game to Steam with your launch options and follows it until it ends, so playtime
counts. Install, Verify files and Uninstall open Steam’s own dialogs. On Linux, a Steam game’s
settings choose the Proton build Steam runs it with, GE-Proton included, next to its ProtonDB
rating. Steam rewrites its settings when it exits, so Irori changes them only while Steam is
closed and asks to close it first; in Steam’s Game Mode the choice stays in Steam. Irori’s
Flatpak reads a Flatpak Steam and starts the Steam installed on your system.

## itch.io

Turn itch.io on in Settings › General › Integrations, or from its account card, and log in with
an API key. Irori downloads the best upload for your system (resumable), unpacks zip and tar
archives and finds the program to start.

## Battle.net, EA app, Ubisoft Connect and Rockstar

Irori never handles these accounts itself. The Stores page sets each launcher up once, in a Wine
prefix of its own with the Wine build you pick (natively on Windows), using the vendor’s official
installer. You sign in and install games inside the launcher; Irori reads its local data, lists
the games and starts them, and follows the game rather than the launcher for playtime. Only
installed games are listed: the EA app keeps the games you own but haven’t installed encrypted,
with no way for another program to read them, so those stay in the EA app.

## Microsoft Store and PC Game Pass

On Linux, turn on the Xbox store (Settings › General › Integrations) and sign in with your
Microsoft account: the games you bought on the Microsoft Store join your library, and so does
every PC Game Pass game while your membership lasts. Irori installs them itself from the same
download queue as everything else, resumable and with updates that only fetch what changed,
checks each game’s licence and decrypts it for the length of a session, leaving the files on disk
encrypted. Games run through the open-source Nexus Runtime, a Proton build with Xbox’s game
runtime, which the Wine manager downloads in one click. Offline play makes this computer the
account’s offline PC, so licensed games start without a connection. Irori builds on what Xodus
and Nexus Launcher worked out, natively; neither needs to be installed. Sign-in needs Irori’s
sign-in window.

On Windows, games the Xbox app or the Microsoft Store installed, PC Game Pass included, show up
by themselves with their own art and size, and start in one click; the Xbox app installs, updates
and removes them. An optional Xbox account works on every system: it adds the account’s
playtime, last played times, achievements and store art, and lists PC games you played that
aren’t installed, so their hours count in your stats. Only Windows installs and plays them.
