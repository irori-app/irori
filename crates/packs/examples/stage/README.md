# Five desktop layouts

Start in **Theme Studio → Customize → Theme gallery**. Go to the next page and choose a project. Save a copy before editing. Pick **Try now**. Enable layout for Library and Game page. Turn on motion if you want transitions.

The screenshots use fictional games. Some are missing art or an installed program so you can see how the layout handles gaps.

| Project | Preview | Try this |
| --- | --- | --- |
| [Console](console.json) | ![Console layout](../../../../docs/screenshots/theme-studio/stage/console.webp) | Your recent games and favorites come first. With no history, the first game with art takes the big tile. Choose Edit to move games or pin a widget. |
| [Cinema](cinema.json) | ![Cinema layout](../../../../docs/screenshots/theme-studio/stage/cinema.webp) | Pick a recent game beside the large banner. Select it again or click the banner to open the game. |
| [Minimal](minimal.json) | ![Minimal layout](../../../../docs/screenshots/theme-studio/stage/minimal.webp) | Browse icons with a compact sidebar. Games without art keep their names. Press Ctrl+B to expand the sidebar. |
| [Arcade](arcade.json) | ![Arcade layout](../../../../docs/screenshots/theme-studio/stage/arcade.webp) | Scroll the carousel and pause on a game for a silent local video. With fewer than two favorites, the carousel fills from your library. |
| [Dashboard](dashboard.json) | ![Dashboard layout](../../../../docs/screenshots/theme-studio/stage/dashboard.webp) | Hover over the chart or tab to it and press ← or →. Each bar covers two days. Pick a game in Most played to see its details. |

Arcade needs motion, game previews, FFmpeg and a local preview video on the game. It waits at least 650 ms, plays once for up to ten seconds and stops when you leave. No video is downloaded. Without a clip you see the logo, artwork or game name. GIF covers still work in Panel and Icons.

Dashboard can display the weekly series from [Pulso](../../../../examples/extensions/pulso/index.js) if the extension is installed, enabled and has data. The tile stays hidden otherwise. All five game pages leave room for extensions.

## Make one your own

In **Widgets → Library → Layout**, choose a dock, motion and finish. Use Classic to place panels around the collection. Pick a side to add a widget, then select a size. You can change the widget on the Widgets tab. Choose Auto to restore the usual arrangement. Use Apply to send the changes to your draft.

A linked copy follows the original widget’s contents. Move or resize the copy independently. Unlink it before changing its contents. The Selection widget can follow a shelf in its own area. For preview on click, keep hover selection off.

My games uses the native Panel or Icons renderer with up to 96 visible games from the first 256 library entries. The preview is read-only. Your personal arrangement and media stay local. Filters, small windows and missing artwork can change the final layout. Use Try now for a full check.

## Edit in code

Use a desktop build with extensions. From the repository root, create the examples in a new folder and open one in a temporary profile.

```sh
work=$(mktemp -d)
export IRORI_HOME="$work/profile"
python3 crates/packs/examples/studio_gallery.py --stage "$work/themes"
theme="$work/themes/community.irori-r44-dashboard"
target/quick/irori --pack-dev "$theme"
```

Each top-level JSON file describes the widgets in the desktop library. The gallery and ZIPs share these files and the layouts in [game](game/). The pack IDs keep their original R44 names so you can update an existing installation. Arcade also uses [Prisma](../prisma-library.json).

In Dashboard, try changing the left panel width from 24 to 30. Move the collection and bottom panel to x = 30 and reduce both widths to 70. Coordinates are percentages of the space below the toolbar. Keep at least 40% of each dimension for the collection and 15% for other areas. Rectangles must stay inside the canvas without overlapping. When a region is missing or the window gets too small, the widgets share a scrollable area above your games. Alerts, search and recovery remain available.

For reusable widgets, give both tiles stable IDs. Map the copy to the original in `stage.links`. Keep the copy’s own parts as a fallback. Both widgets must be unmounted. Never chain links. Use `stage.timing` to delay an area by up to 350 ms. For example, Dashboard brings the collection in after 75 ms. Explicit scene animations take priority for page entry.

## Share a theme

Use the [code guide](../studio-guide/code.md) to check and build your ZIP. Use `scenes.desktop.library.stage.v1` in `requires_features` when a project needs this layout. Older readers may skip optional widgets. Check the preview, metadata, labels and license. Share the pack or an editable draft, never your profile. To review other people’s drafts, open a local folder from the gallery. The bundled projects do not require a network connection.

[All fields](../SCENES.md) · [Sharing checklist](../COMMUNITY.md)
