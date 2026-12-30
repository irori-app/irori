# Five desktop themes

[First theme](../studio-guide/README.md) · [Design your own](../studio-guide/design.md) · [Edit with code](../studio-guide/code.md) · [Troubleshooting](../studio-guide/help.md)

**In Irori**, open **Theme Studio → Customize → Theme gallery**. Page 2 has Console, Cinema and Minimal. Page 3 has Arcade and Dashboard. Each includes a matching game page.

**Prefer a ZIP?** Choose one below. In **Settings → Appearance → Theme**, scroll to **Installed packs → Import file**. Choose the ZIP without extracting it. Review the preview and confirm. Use **Try** to select the installed pack, enable **Layout** for **Library** and **Game page**, then choose **Apply**. **Motion** is optional. [Save your current look first](../studio-guide/README.md#1-save-your-current-look).

| I want to… | Preview | Installable pack |
| --- | --- | --- |
| Move tiles | [Console](#console) | [Download Console](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/console.irori-pack.zip) |
| See the artwork | [Cinema](#cinema) | [Download Cinema](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/cinema.irori-pack.zip) |
| Browse by icon | [Minimal](#minimal) | [Download Minimal](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/minimal.irori-pack.zip) |
| Browse a carousel | [Arcade](#arcade) | [Download Arcade](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/arcade.irori-pack.zip) |
| Check play stats | [Dashboard](#dashboard) | [Download Dashboard](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/dashboard.irori-pack.zip) |

These screenshots use fictional games. The missing artwork is intentional. Open a game page below to compare it with the library.

## Console

Your recent games and favorites get the biggest tiles. With no history or favorites, the first game with artwork gets the spotlight. Open **Library → Edit** to move or resize a game.

[Download Console ZIP](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/console.irori-pack.zip) · [Library settings](console.json) · [Game page settings](game/console.json)

![A wide Northbound tile sits next to a large Amber Dunes cover and a clock.](../../../../docs/screenshots/theme-studio/stage/console.webp)

<details>
<summary>See the Console game page</summary>

![Northbound has a cover on the left, a wide title banner and a Play button on the right.](../../../../docs/screenshots/theme-studio/stage/console-game.webp)

</details>

[Watch a tile move and grow](../studio-guide/README.md#4-make-a-game-stand-out)

## Cinema

Select a recent game beside the banner. Pick it again or click the banner to open it. A game without a logo shows its title instead.

[Download Cinema ZIP](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/cinema.irori-pack.zip) · [Library settings](cinema.json) · [Game page settings](game/cinema.json)

![A wide Northbound banner with five recent games on the right.](../../../../docs/screenshots/theme-studio/stage/cinema.webp)

<details>
<summary>See the Cinema game page</summary>

![Amber Dunes fills the header above the cover, Play button and details.](../../../../docs/screenshots/theme-studio/stage/cinema-game.webp)

</details>

<details>
<summary>Watch the banner change as the selection moves</summary>

![Watch the banner change as the selection moves](../../../../docs/screenshots/theme-studio/stage/cinema.gif)

</details>

## Minimal

Press **Ctrl+B** to expand or collapse the sidebar. Games without pictures keep their names. This theme starts with still images.

[Download Minimal ZIP](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/minimal.irori-pack.zip) · [Library settings](minimal.json) · [Game page settings](game/minimal.json)

![Two rows of game icons on a light background, with the names Echo and Mist in place of missing icons.](../../../../docs/screenshots/theme-studio/stage/minimal.webp)

<details>
<summary>See the Minimal game page</summary>

![Amber Dunes on a light page with a small centered cover above the title.](../../../../docs/screenshots/theme-studio/stage/minimal-game.webp)

</details>

## Arcade

Scroll over the covers. The center game changes the background. With fewer than two favorites, the carousel also uses games from your library. Pause on a game for a [silent local preview](../studio-guide/help.md#a-gif-or-video-stays-still).

[Download Arcade ZIP](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/arcade.irori-pack.zip) · [Library settings](arcade.json) · [Game page settings](game/arcade.json)

![Angled covers frame Spark in the center of a carousel.](../../../../docs/screenshots/theme-studio/stage/arcade.webp)

<details>
<summary>See the Arcade game page</summary>

![Spark with a wide title panel, large cover and Play button in separate columns.](../../../../docs/screenshots/theme-studio/stage/arcade-game.webp)

</details>

<details>
<summary>Watch the carousel and background follow the selection</summary>

![Watch the carousel and background follow the selection](../../../../docs/screenshots/theme-studio/stage/arcade.gif)

</details>

## Dashboard

Hover over the chart, or tab to it and use **←** and **→**. Each bar covers two days. Pick a game under **Most played** to change the preview. Try the [optional Pulso widget](../studio-guide/extensions.md).

[Download Dashboard ZIP](https://raw.githubusercontent.com/irori-app/irori/1e35cd640d809cfef9e75e2ade2405a09047b6e1/crates/packs/examples/stage/downloads/dashboard.irori-pack.zip) · [Library settings](dashboard.json) · [Game page settings](game/dashboard.json)

![A clock, playtime and activity chart sit beside the library. Most played appears below.](../../../../docs/screenshots/theme-studio/stage/dashboard.webp)

<details>
<summary>See the Dashboard game page</summary>

![Blue Reef has a clock above the controls, with its cover beside the title.](../../../../docs/screenshots/theme-studio/stage/dashboard-game.webp)

</details>

## For theme authors

The [code guide](../studio-guide/code.md) explains how to build these packs, change their colors and move the panels. Each library file here supplies the widgets. The [game files](game/) supply the matching game pages. Arcade also uses [Prisma](../prisma-library.json). The original pack IDs stay the same so existing installations can update.

[Widget fields](../SCENES.md#desktop-library-widgets) · [Sharing checklist](../COMMUNITY.md#english)
