# Desktop components

Open any of the three drafts in Theme Studio. Use Create → Advanced, select the library collection or a widget and expand Finish. The .irori-card export contains the selected recipe, author, license and referenced motion rules. Importing adds a gallery entry. Apply it explicitly to the destination. A name collision with a different definition creates a numbered copy. A destination reset clears overrides. Selecting the default removes its binding. Both edits are undoable.

## Editing JSON

A desktop scene can include a version 1 `cards` object alongside the existing layout. The examples are complete drafts. The fragment below goes inside `scenes["desktop.library"]`. To make a standalone component, save the inner object without bindings.

```json
{
  "cards": {
    "version": 1,
    "definitions": {
      "compact": {
        "name": "Compact",
        "author": "Irori contributors",
        "license": "MIT",
        "version": 1,
        "controls": ["reverse", "gap"],
        "defaults": {"gap": 0.375},
        "root": {
          "kind": "row",
          "children": [
            {"kind": "cover", "shape": "square", "width": 2.25},
            {"kind": "title"},
            {"kind": "time", "width": 5, "when": {"all": ["played"], "from": 24}}
          ]
        }
      }
    },
    "bindings": {"list": {"use_id": "compact", "values": {"reverse": true}}}
  }
}
```

- **Arquivo** uses the native list's first cell. The adjacent sortable columns and native actions remain available.
- **Cinema** uses the same overlay recipe in the grid and favourites shelf. The badge contribution is optional. Artwork, title and focus keep working without the example provider.
- **Painel** combines the list, shelves, responsive details and an independent game page binding on the playtime widget. The outer board changes layout below 48 rem. A nested row can wrap at a different threshold.

A theme can use a registered slot kind and an extension ID. For example, set `provider` to `example.badge` for a `badge` part. Within a desktop game scene set `cards.sections.third` to the provider of a `game_page_section` and place a `third` widget. Named slots take precedence. A missing provider never silently borrows another provider’s widget. The theme cannot install or authorize an extension.

Run `irori pack check PATH --hub` on an exported pack. For local development unpack a copy and run `irori --pack-dev DIRECTORY`. Edit its manifest with the desktop layout enabled. A failed reload retains the last valid preview. The reader validates the document again and shares unchanged recipe objects when the previous document is live. Use a new filename when saving a draft. Older readers may ignore the optional cards and show native controls. For mandatory support, specify a minimum Irori version and the relevant `scenes.desktop.library.cards.v1` or `scenes.desktop.game.cards.v1` capability in `requires_features`.

See [field ranges and defaults](../SCENES.md#field-contract) and the [offline schema](../../src/pack-v2.schema.json).
