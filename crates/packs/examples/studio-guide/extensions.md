# Add data from an extension

[First theme](README.md) · [Dashboard](../stage/README.md#dashboard) · [Code guide](code.md)

A **theme** decides where a widget appears. An **extension** can supply its data. Installing a theme doesn't install an extension or grant it access to your library.

## Try Dashboard

The clock, playtime and 28-day sessions chart work without Pulso. The chart counts completed sessions, skipping crashes and hidden games. Each bar combines two days.

Dashboard also has space for **Pulso**, an optional example extension. It reads your library, counts games you have played and supplies seven **sample values**. Those values demonstrate a chart. Your personal history appears in the built-in sessions chart.

If you only want the theme, skip Pulso. The extra tile stays hidden when there's no data.

## For extension authors

Read the [permission request](../../../../examples/extensions/pulso/extension.json) and [example code](../../../../examples/extensions/pulso/index.js) first. From the repository root, use an Irori build with extension support and the extension host available.

```sh
irori ext check examples/extensions/pulso --hub
irori ext test examples/extensions/pulso --event collection.filter
```

Look for a collection named `weekly` with seven values. This test runs the example without installing it.

[Dashboard's library file](../stage/dashboard.json) connects the tile to that collection. The part inside the tile looks like this.

```json
{
  "source": "extension",
  "value": "example.pulso:weekly",
  "hide_empty": true,
  "binding": { "series": true }
}
```

The text before the colon is the extension ID. The text after it is the collection ID. `series` draws the values as bars. `hide_empty` hides the tile if the collection has no data.

To check a missing tile, open **Review → Dependencies**. Check whether the extension is enabled and whether it has sent a collection. Test your layout with the extension disabled too. All five game pages include space for extension content when available.

[Build your first extension](../../../../examples/extensions/README.md) · [Extension permissions and development](../../../../docs/EXTENSIONS.md) · [Widget reference](../SCENES.md#desktop-library-widgets)
