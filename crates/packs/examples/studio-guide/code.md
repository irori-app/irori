# Edit a theme with a text editor

[Visual guide](README.md) · [Five downloads](../stage/README.md) · [Extension widgets](extensions.md)

A theme is a folder with a `manifest.json` file and a preview image. Try three small changes to **Dashboard**. Save after each change and check the result in Irori.

## Get a working copy

**From a ZIP**, [download Dashboard](../stage/README.md#dashboard), extract a copy and open `manifest.json` in a text editor. Keep the original ZIP. For regular installation leave the ZIP intact.

**From source**, use Python 3 and a [desktop build with extension support](../../../../INSTALL.md#build-from-source). Run this in Bash from the repository root. Change `bin` if your executable lives elsewhere.

```sh
work=$(mktemp -d)
export IRORI_HOME="$work/profile"
bin=target/quick/irori
python3 crates/packs/examples/studio_gallery.py --stage "$work/themes"
theme="$work/themes/community.irori-r44-dashboard"
echo "$theme"
"$bin" --pack-dev "$theme"
```

Open the printed folder in your editor. Keep the terminal open. The temporary profile starts empty, so add a few games to see covers. The five packs keep their original `r44` IDs for updates. If you extracted a ZIP instead, use the same commands, skip the Python line and set `theme` to the folder containing your manifest.

## 1. Change the accent

Under `seed`, change `"accent": "#51dfc2"` to `"accent": "#ff9960"`. Look at the highlight on the selected game. To restore the original teal, change the value back.

## 2. Change which games appear

In `scenes` find `desktop.library`, then `widgets` and `tiles`. Find the tile whose `id` is `recent`. Its query sorts by minutes played. Change `"order": "minutes"` to `"order": "recent"` and `"limit": 4` to `"limit": 3`.

Select a game in the bottom row. The adjacent `cover` tile follows that selection because its binding has `"follow": true`. Select the same game again to clear it.

## 3. Widen the left panel

Find `panes` under `widgets → desk → stage`. Replace the `panes` value with the following object, including the braces.

```json
{
  "collection": [30, 0, 70, 72],
  "left": [0, 0, 30, 100],
  "bottom": [30, 72, 70, 28]
}
```

Each rectangle uses percentages in this order — left edge, top edge, width, height. The left panel grows from 24% to 30%. Moving both other areas to 30% and giving them 70% width keeps all three inside the window without overlaps.

The collection needs at least 40% in each dimension. Other areas need 15%. On small windows, widgets can stack above the collection.

## Check and share

Close the preview. In the same terminal, run each command after the previous one succeeds.

```sh
"$bin" pack check "$theme" --hub --strict
"$bin" pack build "$theme" --output "$work/theme.irori-pack.zip"
"$bin" pack check "$work/theme.irori-pack.zip" --hub --strict
```

Test the ZIP with **Settings → Appearance → Theme → Installed packs → Import file**. Before distributing your own version, give it a unique ID and name, update the preview and credits, then rebuild and check it. Share only the pack. [Review checklist](../COMMUNITY.md#english)

## Go further

- **Reuse a widget.** In [Dashboard](../stage/dashboard.json), `stage.links` maps `game-clock` to `clock`. Each tile needs a stable ID. Keep fallback content in the copy. Neither tile can be mounted inside another widget. Link directly to the original.
- **Time an entrance.** Dashboard delays the collection by 75 ms. `stage.timing` accepts up to 350 ms per area. Explicit scene animations take priority on entry.
- **Design a game page.** Compare [Cinema](../stage/game/cinema.json) and [Minimal](../stage/game/minimal.json). They use the same building blocks in different arrangements.
- **Support older readers.** Declare `scenes.desktop.library.stage.v1` in `requires_features` when the layout depends on these areas. [All fields](../SCENES.md)

<details>
<summary>Four extra exercises from the original gallery</summary>

These examples are separate from the five themes. In the same terminal, run `python3 crates/packs/examples/studio_gallery.py "$work/exercises"`. Point `theme` at one of the folders below and start the preview again with `"$bin" --pack-dev "$theme"`.

| Folder | Try this |
| --- | --- |
| [community.irori-panel](../library-panel.json) | Change `"gap": 2` to `"gap": 1`. To add a clock, replace the empty `tiles` list with `[{"id":"clock","span":2,"parts":[{"source":"clock"}]}]`. |
| [community.irori-argila](../desktop-studio/Irori-Argila.irori-draft) | Change the accent and compare it on a light background. |
| [community.irori-icones](../community.irori-icones/manifest.json) | Swap icons for covers in the dashboard. |
| [community.irori-prisma](../prisma-library.json) | Find the last `"initial": "focus"` and change `"focus"` to `"fan"`. |

![Prisma with a fan of covers above the library](../../../../docs/screenshots/theme-studio/library/prisma.webp)

</details>
