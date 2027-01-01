# Help with desktop themes

[First theme](README.md) · [Downloads](../stage/README.md) · [Design guide](design.md)

## Switch back

| Where you are | What to do |
| --- | --- |
| Comparing two looks | Press **Esc** to continue editing. |
| Moving a game | Press **Esc** to cancel the move. **Cancel** discards unsaved tile edits. |
| Installed a copy and haven't applied it | Choose **Cancel**. Your current look stays in place. |
| Already applied the theme | Go to **Settings → Appearance → Theme** and scroll past **Pack slots**. Open **Appearance profiles**, select your saved look and choose **Apply**. |
| Forgot to save the old look | In **Appearance profiles**, choose **Undo → Apply**. Irori remembers one previous look. Reinstall any missing packs first. |
| Want the original grid | In **Theme Studio → Widgets → Library**, pick **Classic**, apply the change to the draft and [apply the theme](README.md#3-use-it-in-your-library). Panel and Icons keep their saved positions. |

If Irori cannot open normally, close it and start it with `irori --safe-mode`. Disable the affected pack in Appearance, then restart normally.

## I can't find Theme Studio

On desktop, open **Settings → Appearance → Theme**. Scroll past **Pack slots**. [See the buttons](../../../../docs/screenshots/theme-studio/stage/where-to-start.webp). You need a build with Theme Studio and extension support. An older build can have the same 1.7.1 version number.

## Only the colors changed

Open **Theme Studio → Customize → Mix installed packs**. Select the installed theme and check **Layout** for **Library** and **Game page** separately. Choose **Apply**. A resource you pinned to another theme can override the main choice.

## A tile, icon or panel looks different

- Clear the library search and use grid view. A small window may stack widgets above your games. Widen it to see side panels.
- A game without an icon can show a cover or a name. [Change its image](design.md#choose-the-picture).
- **My games** shows a sample. It can show up to 96 visible games from the first 256 entries. Use your library to check the full collection.
- Missing the weekly chart? [Check the optional Pulso extension](extensions.md). The built-in sessions chart uses your own play history.

## A GIF or video stays still

Check **Reduced motion** first. When it's on, Irori keeps previews still.

**GIFs** — Turn on **Animated artwork** in Settings. In **Library → Edit**, check the tile's playback mode. A focused tile needs the selection outline. A custom file takes priority over the game's cover. [File limits and playback options](../LIBRARY_SHELF.md)

**Arcade** — In the game's **Edit details → Media**, choose a local **Preview video** and save. Enable **Game previews** in Settings and **Motion** for Library. Irori needs FFmpeg, a tool for reading videos. Leave the Irori window active and pause on the center card. The clip plays silently once for up to ten seconds. Arcade never downloads a clip.

## A ZIP won't install

Choose **Import file** under **Installed packs** in Appearance. Select one file ending in `.irori-pack.zip`. If you downloaded a bundle, extract the outer archive first. Keep the individual theme ZIPs intact. An editable `.irori-draft` opens in **Theme Studio → Project**.
