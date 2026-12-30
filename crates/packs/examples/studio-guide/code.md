# Change a theme with a text editor

[Back to the visual guide](README.md)

A theme has a file called `manifest.json`. It tells Irori what to show. Try changing one setting and watch the result.

## Get the four examples

Use Python 3 and the [desktop build from this branch](../../../../INSTALL.md#build-from-source). Open a Bash terminal in the project folder. These commands create a separate test profile. Add a few games if it starts empty. The screenshots show real games, while the packs use fictional preview art.

```sh
work=$(mktemp -d)
export IRORI_HOME="$work/profile"
bin=target/quick/irori
python3 crates/packs/examples/studio_gallery.py "$work/themes"
theme="$work/themes/community.irori-panel"
echo "$theme"
"$bin" --pack-dev "$theme"
```

If your Irori executable is somewhere else, change the `bin` line. Keep this terminal open. Open the folder it printed in your text editor. To try the carousel, replace `community.irori-panel` with `community.irori-prisma` in the `theme` line and run the last three commands again.

| Folder ending | What to try |
| --- | --- |
| [panel](../library-panel.json) | Change the space between games. |
| [argila](../desktop-studio/Irori-Argila.irori-draft) | Change the accent color. |
| [icones](../community.irori-icones/manifest.json) | Swap icons for covers in the dashboard. For the simple icon grid in the guide, choose **Widgets → Library → Icons**. |
| [prisma](../prisma-library.json) | Find the last `"initial": "focus"` and replace `"focus"` with `"fan"`. |

## Try a tighter grid

In Panel's `manifest.json`, find `"gap": 2`. Change the number to `1` and save. The tiles should move closer together. If nothing changes, clear the search box, switch to grid view and check that the Library layout is enabled.

To add a clock, replace the empty brackets after `"tiles":` with this list. Leave the comma after the list.

```json
[{"id": "clock", "span": 2, "parts": [{"source": "clock"}]}]
```

## Check and share

Close the preview. In the same terminal, run each command after the previous one succeeds.

```sh
"$bin" pack check "$theme" --hub --strict
"$bin" pack build "$theme" --output "$work/theme.irori-pack.zip"
"$bin" pack check "$work/theme.irori-pack.zip" --hub --strict
```

Try the ZIP under **Settings → Appearance → Import file**. Before sharing your own version, give it a new ID and name, update the credits and preview, then rebuild the ZIP. The checks run locally.

[More settings](../SCENES.md) · [Optional extension data](../DESKTOP_IMAGES.md) · [Sharing checklist](../COMMUNITY.md)
