---
title: Activity and stats that show how you play
seoTitle: 'Game playtime tracker with interactive Year in Review, monthly hours and offline emulator achievements'
description: 'Time sessions locally, take the Year in Review quiz with 4:5/9:16 share cards, log monthly hours and track offline Xenia, ReXGlue, RPCS3 and shadPS4 achievements.'
tag: Activity
summary: Interactive Year in Review (top-3 quiz, 4:5 and 9:16 share cards), monthly hour entry, 365-day heatmap, offline emulator achievements, Album and Journal kept locally.
icon: chart
screen: stats
flow: activity
order: 14
updated: 2026-12-28
related: [library, playing, performance]
highlights:
  - title: Interactive Year in Review and share cards
    body: Guess your top 3 most-played games in the quiz, review busiest days, longest sessions, screenshots and clips, and copy 4:5 summaries or 9:16 stories.
  - title: Monthly playtime entry
    body: Log total hours played during a month without knowing exact dates; they count toward your yearly total without distorting your longest single session.
  - title: Offline emulator and store achievements
    body: Track Steam, GOG, Epic, Xbox, PSN, RetroAchievements, RPCS3, shadPS4, Xenia Canary/Edge and ReXGlue PC ports via event-driven save watching without idle scans.
  - title: Interactive Activity heatmap and status jump
    body: Responsive playtime heatmap up to 5120px ultrawide with day drill-down, click-to-jump from play status to matching Library games and LB/RB gamepad tabs.
  - title: Two-way playtime sync and launcher process tracking
    body: Merges local sessions with store totals and lets you specify which game process to watch when a title launches through an external wrapper.
  - title: Stored only on your PC
    body: Sessions write to sessions.jsonl in your local state folder and are never sent to any analytics server.
---

## Counted by Irori, not guessed

Irori times every game it launches from start until the game exits. For titles owned by Steam, Battle.net, the EA app, Ubisoft Connect or Rockstar, Irori follows the actual game process rather than the wrapper launcher, and on Linux you can tell Irori which process to watch for custom games that use a separate launcher.

Stores maintain their own playtime totals too. Irori syncs playtime across Epic Games, GOG, itch.io, Steam (including last-played and recent activity times), Xbox and read-only PlayStation Network, keeps the higher total and counts base games only so DLC entries never double-count your hours.

## Interactive Year in Review and monthly hours

Select any year you played to open the interactive **Year in Review**:

- Test yourself with the **top 3 most-played games quiz** before revealing the rankings.
- See which days of the week and hours of the day you played most, alongside your longest sessions, screenshots and replay clips.
- Copy a **4:5 summary card** or a vertical **9:16 story** straight to your clipboard to share.
- Remember playing 20 hours in June without remembering the exact days? Add **monthly hours** directly: they count toward your month and year totals without turning into one fake 20-hour session.

## The Activity page

**Activity** (available on desktop and inside Big Screen's **Media & Activity** hub) presents clean overview cards, a responsive playtime heatmap that scales cleanly across `16:9`, `21:9` and `32:9` screens, and full `LB` / `RB` controller tab cycling:

- Playtime breaks down by week, month, year or all time against the previous period, with click-to-drill-down on heatmap days and bars, midnight session splitting, streaks, comebacks and horizontal top-played cover cards.
- Click any play status (`Plan to play`, `Playing`, `On hold`, `Beaten` or `Abandoned`) to jump straight to the matching games in your Library.
- **Backlog** tracks your yearly completion goal and pace; **Journal** links daily notes for each game with captured screenshots; **Album** gathers Steam and Irori screenshots without duplicating files on disk.

## Achievements everywhere, without idle scans

Irori aggregates achievements and trophies from GOG, Epic Games, Steam, Xbox (localized on Linux), PlayStation Network, **RPCS3** (PS3), **shadPS4** (PS4), **Xenia Canary**, **Xenia Edge**, supported **ReXGlue** PC ports and **RetroAchievements**.

Local emulator achievement tracking watches save and config paths on demand instead of scanning in the background, releasing lost configs safely after bounded retries and recovering cleanly from partially written first saves. For DRM-free or offline copies that keep local achievement files next to the game, **Read achievements from game files** reads Goldberg, `gbe_fork`, CODEX and RUNE records read-only.

## Private by default

All session history lives locally in `sessions.jsonl` inside Irori's state folder. Irori collects zero telemetry or analytics, so your play history never leaves your machine.
