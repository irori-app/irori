# Author and test a desktop pack

[Visual guide](README.md) · [Guia em português](pt-BR.md) · [Scene fields](../SCENES.md) · [Supported surfaces](../SURFACES.md) · [Schema](../../src/pack-v2.schema.json)

A theme is declarative JSON plus assets. Irori renders the native controls and owns actions such as opening game details. The generator below runs on a contributor's machine to assemble examples. Players only need the resulting ZIP and a compatible Irori build.

## 1. Create an isolated workspace

Use a checkout of this branch, Python 3 and a build with Addons enabled. Run the shell examples from the repository root in the same Bash session. If building locally, follow the [build prerequisites](../../../../CONTRIBUTING.md) and run `cargo build --locked --profile quick -p irori -p irori-ext-host`. Set `IRORI_BIN` to the executable path or leave it unset to use Irori on PATH. On Windows, use the equivalent environment variables and the local executable.

```sh
work=$(mktemp -d)
export IRORI_HOME="$work/profile"
bin="${IRORI_BIN:-irori}"
python3 crates/packs/examples/studio_gallery.py "$work/themes"
theme="$work/themes/community.irori-panel"
"$bin" pack check "$theme" --hub --strict
"$bin" --pack-dev "$theme"
```

Keep the terminal open. Edit the generated manifest with another window. A new profile has no games. Add a local game, use grid view, clear search and enable the library layout. Close the preview before importing a ZIP. Start normally without `--pack-dev` to leave development mode. The temporary profile applies only to processes started with this environment.

## 2. Make one visible change

In [Painel](../library-panel.json), find `scenes["desktop.library"].widgets.desk.shelf`. Replace only the value of `shelf` with the object below. Keep the literal period in the scene key. Save and move between two games with the arrows. Expect tighter spacing, titles and a glow around the focused item.

```json
{
  "recipe": "panel",
  "effect": "glow",
  "playback": "focus",
  "economy": true,
  "gap": 1,
  "radius": 2,
  "titles": true,
  "tint": false,
  "highlights": true
}
```

| Field | Choices | What to test |
| --- | --- | --- |
| `recipe` | `classic`, `icons`, `panel` | Switch back to Classic, then return to Panel |
| `gap`, `radius` | Integers 0 through 4 and 0 through 6 respectively | Small window and large UI scale |
| `titles`, `tint`, `highlights` | Boolean | Long names, missing artwork, no favorites |
| `effect` | `outline`, `zoom`, `glow`, `lift`, `swing` | Move focus with reduced motion on and off |
| `playback` | `inherit`, `still`, `hover`, `focus`, `visible` | Active window, visible panel, personal art assigned |
| `economy` | Boolean | Limit the panel to one moving image instead of up to four |

For a first widget, replace the empty `widgets.tiles` array with this value. In Panel, a clock occupies two columns on the first page when the space is available. A personal reservation can displace it.

```json
[
  {
    "id": "local-clock",
    "span": 2,
    "layout": { "cell": 0 },
    "parts": [{ "source": "clock" }]
  }
]
```

Keep widget IDs stable across releases. Personal moves are tied to those IDs. A theme should never include a player’s settings file, game keys, folder contents or private GIFs. See [media behavior](../LIBRARY_SHELF.md) and [the portable widget format](../SCENES.md#desktop-authoring-in-r40).

## 3. Pick the right source

| Example | Editable input | How it becomes a pack |
| --- | --- | --- |
| [Argila](../desktop-studio/Irori-Argila.irori-draft) | Studio draft | Open in Project to edit. The generator maps this fixture's appearance and scenes. Export other drafts through Studio. |
| [Prisma](../prisma-library.json) | One scene | Replace the entire `desktop.library` scene in the Ícones shell. The generator changes the ID and requires the cards feature. |
| [Ícones](../community.irori-icones/manifest.json) | Manifest | Reuse the image slots, widget pages, named cards and data bindings. The generator supplies a WebP preview. |
| [Painel](../library-panel.json) | Minimal manifest | Pair it with the gallery thumbnail. Cards are filled from the player's collection. |

[The generator](../studio_gallery.py) refuses to overwrite an existing output directory. Use a fresh path on the next run. The example manifests use the branch's version number. Check required features against the build you support. The version string alone cannot distinguish a development snapshot from the published 1.7.1.

## 4. Add optional extension data

[Pulso](../../../../examples/extensions/pulso/index.js) provides a collection named `weekly`. Its [permission declaration](../../../../examples/extensions/pulso/extension.json) requests library read access. Inspect it before installing. A theme can consume the projected data without running JavaScript inside the theme.

```sh
"$bin" ext check examples/extensions/pulso --hub
"$bin" ext test examples/extensions/pulso --event collection.filter
```

Use `source` set to `extension` and `value` set to `example.pulso:weekly` on a part. Enable `binding.series` to render the counts. See [the full binding](../desktop-author.json). Test with Pulso enabled, disabled and with no played games. Provide empty and unavailable labels. Document the provider separately so players can use the rest of the theme without it. See [extension permissions and review](../../../../docs/EXTENSIONS.md).

## 5. Package and reproduce

Run from the same terminal. Keep the output ZIP outside the source folder. Change the name, ID, credits, version and preview before distributing a fork. Use your own screenshot and keep records of asset licenses. For publication, see the [community review process](../COMMUNITY.md).

```sh
for folder in "$work"/themes/community.irori-*
do
    archive="$work/$(basename "$folder").irori-pack.zip"
    "$bin" pack check "$folder" --hub --strict || break
    "$bin" pack build "$folder" --output "$archive" || break
    "$bin" pack check "$archive" --hub --strict || break
done
```

Expect four ZIPs and successful validation for both inputs and outputs. Import one with **Settings → Appearance → Import file** in a separate test profile. Confirm its ID and author, choose **Add to Irori**, select the desktop pack and enable the scene layout. Test with no network. Check narrow and wide windows, keyboard, long labels and missing images. Restore your saved appearance profile afterward.

## Troubleshooting

| Symptom | First check |
| --- | --- |
| Only the colors change | Check the active desktop pack, the Layout opt-in for the correct scene, and grid view. Clear search. |
| The fan is missing | Try All and Favorites in the running app. Verify the layout's condition and node references. |
| A GIF is static | Assign local art, save and leave Edit. Check animated artwork, reduced motion, focus and the file limits. |
| An extension row is empty | Check the extension ID, collection ID, permissions and whether the provider has data. |
| Import reports a duplicate | Choose a unique project ID for a fork. Keep the original installed copy intact. |
| Strict validation fails | Read the first field path. Check the schema, asset filenames and case, scene requirements and target build. Rebuild and recheck the ZIP. |
