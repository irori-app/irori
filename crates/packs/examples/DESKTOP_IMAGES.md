# Desktop game images · R42

[Studio guide in Portuguese and English](THEME_STUDIO.md) · [Scene reference](SCENES.md) · [Schema](../src/pack-v2.schema.json)

## Reproduce both examples

Use the sources in this branch, the default features and the repository build prerequisites. The base version is 1.7.1. The new image fields require a build with the R41 reader. Run from the repository root with a fresh destination. Use `--offline` with Cargo if the locked dependencies are already present.

```sh
cargo build --locked --profile quick -p irori -p irori-ext-host
work=$(mktemp -d)
export IRORI_HOME="$work/profile"
cargo run --locked --profile quick -p irori-packs --example desktop_images -- "$work/packs"
for name in horizonte icones
do
    folder="$work/packs/community.irori-$name"
    target/quick/irori pack check "$folder" --hub --strict --json
    target/quick/irori pack build "$folder" --output "$work/$name.irori-pack.zip"
    target/quick/irori pack check "$work/$name.irori-pack.zip" --hub --strict
done
target/quick/irori --pack-dev "$work/packs/community.irori-icones"
```

Expect an empty diagnostics array, two ZIPs and a desktop session. The generator uses Studio's fictional library illustration for the pack listing. The actual media depends on each user's library. A fresh profile has no games. Add a local test entry with a cover and an icon, then a second without an icon. Compare the grid with the shelf, inspect a game and open Ctrl+K. Close the session before testing the other directory. No installation or publication is needed.

## Authoring

Compare [Horizonte](community.irori-horizonte/manifest.json) with [Ícones](community.irori-icones/manifest.json). The [standalone panel](desktop-author.json) is the value of `scenes["desktop.library"].widgets` in Horizonte. This panel contains the shared image settings, including for game details. An example fragment for `widgets.desk.images` follows.

```json
{
  "source": "icon",
  "size": "large",
  "transparent": false,
  "title": false,
  "cover_fallback": false,
  "slots": { "feature": "banner", "shelf": "cover", "game": "cover" }
}
```

Supported slot keys are `grid`, `list`, `shelf`, `orbit`, `widgets`, `feature`, `details`, `game` and `search`. A card definition ID can also be used in the map. Keep IDs distinct from slot names. A tile's `layout.image` overrides its recipe, then the slot and finally the theme default. Omit the field or remove a map entry to inherit. Explicit `auto` requests native behavior. Personal panel overrides are resolved before rendering. The icon can be a user override, local art or a cached original. Icons preserve aspect and transparency. Initials cover absent or unreadable files. Empty titles use a game glyph. Decorative imagery, wallpapers and the search trigger are independent.

R39 panels can keep their existing layout. R40 authoring adds the optional kit, queries, bindings and actions described in [SCENES](SCENES.md). Preserve the feature requirement in the supplied manifests. R41 adds optional media choices. For a R40-only reader remove `desk.images` and each `tiles[].layout.image` including those in saved snapshots and any inherited base. Keep an original copy. The older reader can reject unknown keys.

## Recipe editing in R42

The editor reads card definitions and bindings from `desktop.library` and `desktop.game`. For example, setting a banner on the `cinema` recipe changes `desk.images.slots.cinema` to `"banner"` in the library panel. Inherit deletes that key. The R41 format stays unchanged. Names are labels only. Reusing an ID shares a rule, even if the display names differ. Avoid naming a recipe after a built-in slot. A saved rule with no definition remains visible for cleanup. A recipe without a binding may still be referenced by a kit.

Use Review to inspect dependencies. A provider enabled in the current profile and a collection reported to the launcher are different signals. Neither guarantees results for every game. Local game references and media paths are private. The report identifies their location without displaying those values. Check attachments separately before exporting.

## Extensions and regression checks

[Pulso](../../../examples/extensions/pulso/extension.json) is optional. It subscribes to `collection.filter` and requests library read access. Enabling a theme does not grant permission or install a provider. Use `irori ext check examples/extensions/pulso --hub` and `irori ext test examples/extensions/pulso --event collection.filter` with the host next to Irori. Test also with the extension absent. Tiles relying on it may be empty or hidden by `hide_empty`. The native grid and local game images remain usable.

| Scenario | Expected result |
| --- | --- |
| Old draft, no images object | Native choices survive save, reopen and export |
| Icon with alpha, no network | Centered symbol, no cropping, stable outer box |
| Missing or damaged icon | Initials or available cover if requested |
| Widget edit, cancel, reopen | No project change |
| Apply, undo, switch profile | One history entry, no shared personal override |
| Ctrl+K in a narrow window | Trigger and panel remain independent |

For memory measurements use matching builds and fresh, equal offline profiles. On Linux record RSS from `smaps_rollup` and RssAnon from `status` for the Irori PID. Record a baseline in Appearance, then five open/close cycles and a sample 16 seconds after the last close. Repeat three times for Advanced and Widgets. Compare within-process deltas and report the median and range separately. A library-only run should use the same data with the image fields present and removed. Do not interpret total process RSS as the cost of the editor.
