---
title: Activity and stats that show how you play
seoTitle: 'Game playtime tracker with Activity heatmap, achievements and Year in review'
description: 'Irori times every session locally, merges store playtime across Epic, GOG, Steam, Xbox, PSN and itch.io, and tracks Activity heatmaps, journals and Year in review.'
tag: Activity
summary: Every session timed locally, merged with store totals and displayed across an interactive Activity heatmap, Backlog, Album, Journal and Year in review.
icon: chart
screen: stats
flow: activity
order: 14
updated: 2026-12-16
related: [library, playing, performance]
highlights:
  - title: Sessions timed by Irori
    body: Every game Irori starts is tracked until the real game process exits, including games owned by external launchers.
  - title: Two-way playtime sync
    body: Merges local sessions with store totals from Epic Games, GOG, Steam, Xbox and itch.io while ignoring DLC duplicates.
  - title: Interactive Activity heatmap
    body: Responsive playtime heatmap from 1024px to 5120px ultrawide with click-to-drill-down days, inline play status and LB/RB gamepad tab cycling.
  - title: Achievements from every store
    body: Steam, GOG, Epic Games, Xbox and RetroAchievements, plus read-only Goldberg, gbe_fork, CODEX and RUNE support.
  - title: Year in review stories
    body: Revisit any year you played as full-window stories over your games’ art, ending on a saveable summary card.
  - title: Stored only on your PC
    body: Sessions write to sessions.jsonl in your local state folder and are never sent to any analytics server.
---

## Counted by Irori, not guessed

Irori times every game it launches from start until the game exits. For titles owned by Steam, Battle.net, the EA app, Ubisoft Connect or Rockstar, Irori follows the actual game process rather than the wrapper launcher, so sessions never stop early when a bootstrapper closes.

Stores maintain their own playtime totals too. Irori syncs playtime across Epic Games, GOG, itch.io, Steam (including last-played and recent activity times), Xbox and read-only PlayStation Network, keeps the higher total and counts base games only so DLC entries never double-count your hours.

## The Activity page

**Activity** (available on desktop and inside Big Picture’s **Media & Activity** hub) presents clean overview cards, a responsive playtime heatmap that scales cleanly across `16:9`, `21:9` and `32:9` screens, and full `LB` / `RB` controller tab cycling:

- Playtime breaks down by week, month, year or all time against the previous period, with click-to-drill-down on heatmap days and bars, midnight session splitting, streaks, comebacks and horizontal top-played cover cards.
- Store breakdowns and top-played lists show where your hours went across every store, PC recompilation and emulated console.
- **Backlog** tracks your yearly completion goal, current pace (safely bounded against extreme date horizons) and a timeline of every finished title.
- **Journal** links daily notes (with a compact **New note** picker) for each game with the screenshots captured that day.
- **Album** gathers screenshots per game, reading Steam’s folders and captures saved while playing through Irori without duplicating files on disk.

Every game page also keeps its own playtime total, day-by-day session timeline and play status (`Plan to play`, `Playing`, `On hold`, `Beaten` or `Abandoned`).

## Year in review

Select any year you played to walk through full-window stories layered over your games’ artwork: top titles, month-by-month hours, records, play habits, comebacks and what you started and beat, ending on a summary card you can export as an image.

## Achievements everywhere

Irori aggregates achievements and trophies from GOG, Epic Games, Steam, Xbox, PlayStation Network, **RPCS3** (PS3), **shadPS4** (PS4) and **RetroAchievements** for emulated ROMs. Steam games with Achievement Sets display per-set progress and clearly mark unowned DLC sets instead of mixing them with missing base achievements.

For DRM-free or offline copies that keep local achievement files next to the game, turning on **Read achievements from game files** reads Goldberg, `gbe_fork`, CODEX and RUNE records read-only, names them from Steam’s public list and reports newly earned achievements after a session.

## Private by default

All session history lives locally in `sessions.jsonl` inside Irori’s state folder. Irori collects zero telemetry or analytics, so your play history never leaves your machine.
