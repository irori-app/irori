# Move games and add GIFs

Open your desktop Library in grid view, clear the search box and choose **Edit**.

| To do this | Try this |
| --- | --- |
| Move a game | Drag it or press Space, use the arrows and press Space again. Escape cancels the move. |
| Change pages | Press Page Up or Page Down. |
| Group games | Choose an empty **+**, name a folder and drag games onto it. Resetting the folder puts them back in the library. |
| Keep a spot open | Choose **Reserve** on an empty tile. |
| Use a GIF on just one tile | Select a game or a free tile and choose **GIF · WebP**. Save and leave Edit. |
| Make a picture clickable | Choose **Link game**, then select a game. |
| Change when a tile plays | Pick **On focus**, **On hover**, **Always** or **Off**. Choose **Inherit** to follow the layout. |
| Restore the game artwork | Choose **Use theme**, then **Save**. The tile keeps its size and position. |

**Panel** and **Icons** can use the GIF from a game's **Cover** field. If the tile has a GIF for its own shape, such as an animated icon or wide cover, that takes priority. A file you choose on the tile overrides both.

**GIF not moving?** Turn on **Animated artwork** in Settings. Reduced motion keeps pictures still. Up to four visible tiles can play at once, or one in **Eco** mode. Files added directly to a tile must be at most 8 MiB and 120 frames.

To return to the original grid, choose **Classic** in **Theme Studio → Widgets → Library**. Each layout remembers its own positions.

[Back to the visual guide](studio-guide/README.md)

## Pack authors

Local images can be PNG, JPEG, GIF or WebP, up to 4,194,304 pixels per frame and 6,291,456 pixels total for animation.


Add the following object as `scenes["desktop.library"].widgets` in a compatible desktop theme. Preserve existing widget properties when merging. Earlier readers that reject unknown keys need a separate copy without `desk.shelf`. Never include private media keys in public examples.

```json
{
  "version": 1,
  "rows": 3,
  "desk": {
    "shelf": {
      "recipe": "panel",
      "effect": "lift",
      "gap": 2,
      "radius": 3,
      "titles": true,
      "highlights": true,
      "tint": false,
      "playback": "focus",
      "economy": true
    }
  },
  "tiles": [
    {
      "id": "time",
      "parts": [{"source": "clock"}],
      "layout": {"cell": 0},
      "span": 2
    }
  ]
}
```

The first grid has six columns and three rows at normal width. Images, games and folders have separate local placements for each recipe. Narrow layouts remap them without rewriting the saved coordinates. Only the panel includes desktop widgets. Sidebar, game and explicitly mounted tiles stay with their hosts. See the [scene reference](SCENES.md) for supported values.
