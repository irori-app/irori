# Five desktop layouts

Start in **Theme Studio → Customize → Theme gallery**. Go to the next page and choose a project. Save a copy before editing. Pick **Try now**, enable layout for the Library and turn on motion if you want transitions.

The screenshots use fictional games. Some are missing art or an installed program so you can see how the layout handles gaps.

| Project | Preview | Try this |
| --- | --- | --- |
| [Console](console.json) | ![Console layout](../../../../docs/screenshots/theme-studio/stage/console.webp) | Open the shortcut menu on the floating dock. In the library, choose Edit to move games around the widgets. |
| [Cinema](cinema.json) | ![Cinema layout](../../../../docs/screenshots/theme-studio/stage/cinema.webp) | Select a game in the top row to preview it, then select it again to open it. |
| [Minimal](minimal.json) | ![Minimal layout](../../../../docs/screenshots/theme-studio/stage/minimal.webp) | Browse quiet icons without titles. Use My games to check your artwork. |
| [Arcade](arcade.json) | ![Arcade layout](../../../../docs/screenshots/theme-studio/stage/arcade.webp) | Favorite at least two games. Move through the carousel and watch the featured game change. |
| [Dashboard](dashboard.json) | ![Dashboard layout](../../../../docs/screenshots/theme-studio/stage/dashboard.webp) | Try the activity panel and select a game in the bottom shelf. Select it again to clear the choice. |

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

Each JSON file here is the widgets object in the desktop library scene. The generator combines it with a game page and desktop settings. The in-app starters use the same widgets with Studio defaults. Arcade also uses [Prisma](../prisma-library.json).

In Dashboard, try changing the left panel width from 26 to 30. Move the collection and bottom panel to x = 30 and reduce both widths to 70. Coordinates are percentages of the space below the toolbar. Keep at least 40% of each dimension for the collection and 15% for other areas. Rectangles must stay inside the canvas without overlapping. When a region is missing or the window gets too small, the widgets share a scrollable area above your games. Alerts, search and recovery remain available.

For reusable widgets, give both tiles stable IDs. Map the copy to the original in `stage.links`. Keep the copy’s own parts as a fallback. Both widgets must be unmounted. Never chain links. Use `stage.timing` to delay an area by up to 350 ms. For example, Dashboard brings the collection in after 75 ms. Explicit scene animations take priority for page entry.

## Share a theme

Use the [code guide](../studio-guide/code.md) to check and build your ZIP. Use `scenes.desktop.library.stage.v1` in `requires_features` when a project needs this layout. Older readers may skip optional widgets. Check the preview, metadata, labels and license. Share the pack or an editable draft, never your profile. To review other people’s drafts, open a local folder from the gallery. The bundled projects do not require a network connection.

[All fields](../SCENES.md) · [Sharing checklist](../COMMUNITY.md)
