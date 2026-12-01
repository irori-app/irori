---
title: Stats that show how you play
seoTitle: 'Game playtime tracker with stats, achievements and a year in review'
description: 'Irori times every session, syncs store playtime, and builds Overview, Journeys, Backlog, Discoveries, Album, Journal and Year in review locally.'
tag: Stats
summary: Every session counted locally, merged with store totals and shown across Overview, Journeys, Backlog, Album, Journal and Year in review.
icon: chart
screen: stats
order: 10
updated: 2026-12-01
related: [library, playing, performance]
highlights:
  - title: Sessions counted by Irori
    body: Every game Irori starts is timed until it ends, even games another launcher owns.
  - title: Two-way playtime sync
    body: Merges local sessions with store totals from Epic Games, GOG, Steam, Xbox and itch.io, ignoring DLC duplicates.
  - title: Seven Stats panels
    body: Overview, Journeys, Backlog, Discoveries, Album, Journal and Year in review in one capsule bar.
  - title: Achievements from every store
    body: Steam, GOG, Epic Games, Xbox and RetroAchievements, plus local Goldberg, gbe_fork, CODEX and RUNE files.
  - title: A Year in review
    body: Any year you played, told as full-window stories over your games’ art and ending on a saveable summary card.
  - title: Kept on your computer
    body: Sessions stay in Irori’s own state folder and are never sent to any analytics server.
---

## Counted by Irori, not guessed

Irori times every game it starts, from launch until the game ends. For games another program owns,
such as Steam games or games from Battle.net, the EA app, Ubisoft Connect or Rockstar, it follows
the game’s own processes rather than the launcher, so a session doesn’t end while the game still
runs. The same goes for a game whose own small launcher exits once the game is up.

Stores keep their own playtime too. Irori syncs playtime cleanly across Epic Games, GOG, itch.io, Steam and Xbox, keeps the larger total, and counts games
only, never their DLC, because some stores report a DLC’s playtime as a copy of the game’s.

## The Stats page

Switch across seven panels from the capsule header (**Overview**, **Journeys**, **Backlog**, **Discoveries**, **Album**, **Journal** and **Year in review**):

- Play time breaks down by week, month, year or all time against the period before, with streaks, comebacks and new games.
- Store breakdowns and most-played lists show where your hours went across every store and emulator.
- Backlog tracks a yearly completion goal, your current pace and a timeline of every game you finished.
- Journal pairs your daily notes for each game with the screenshots you took that day.
- Album gathers your screenshots per game, reading Steam’s folders and captures saved while a game ran from Irori without copying them.

Each game’s page shows its own playtime, a day-by-day timeline of its sessions and when you last
played it, and every game can have a play status: plan to play, playing, on hold, beaten or
abandoned.

## Year in review

Pick any year you played, and Irori tells it as full-window stories over your games’ art: your
top games, month by month, records, when you play, comebacks and what you started and beat. It
ends on a summary card you can save as an image.

## Achievements

Achievements come from GOG, Epic Games and Steam, from an Xbox account, and from
RetroAchievements for your ROMs. Steam games that split their achievements into Achievement Sets
show each set with its own progress, and a set for DLC you don’t own is marked as such instead of
looking like locked achievements.

DRM-free and offline copies often keep their Steam achievements next to the game. With “Read
achievements from game files” on, Irori reads the unlocks that Goldberg, gbe_fork, CODEX and
RUNE files hold, without changing them, and names them from Steam’s public list. After a session
Irori asks again, and can tell you what you unlocked.

## Private by default

Sessions are written to `sessions.jsonl` in Irori’s state folder on your computer. Irori sends no
telemetry or analytics, so your play history stays yours.
