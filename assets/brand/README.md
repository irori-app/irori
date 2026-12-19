# Irori brand

| File | Use |
| --- | --- |
| `irori-mark.svg` | The app icon: Linux, Windows, the tray, favicons. Also `packaging/app.irori.Irori.svg`. |
| `irori-macos.svg` | The app icon on Apple's icon grid (824 pt tile on a 1024 canvas, with shadow). Source of `packaging/irori.icns`. |
| `irori-discord.svg` | Full-bleed `1024x1024` icon for Discord Rich Presence (safe for circular and rounded-square crops). Source of `website/public/brand/irori-discord.png`. |
| `irori-glyph.svg` | Tight-cropped bonfire and sword mark without canvas padding. |
| `irori-wordmark.svg` | The name in `currentColor` lettering with `+` and `○` accents. |
| `irori-lockup-dark.svg`, `irori-lockup-light.svg` | Mark and name side by side (`1620x512`), for dark and light backgrounds. |
| `irori-banner.svg` | Dark hero banner (`1024x571`) with tagline for website and promotional use. |
| `packaging/app.irori.Irori-symbolic.svg` | Single-color `#ffffff` silhouette for symbolic Linux tray themes and macOS template mode. |

**The mark.** A pixel-art RPG bonfire with a sword planted through the hearth logs on a `50x71` grid with a subtle LCD cell grid overlay, drawn as an open borderless silhouette so it stands clearly in desktop menus and light or dark UI themes. The `irori` wordmark pairs bold geometric letters with gamepad-inspired `+` and `○` accents above the `i` stems (with a matching LCD grid overlay in the large lockups and banner).

**Colours.** Outline `#190f2b`, hearth logs `#2d1b40`, flame `#c9268a` -> `#ff5f3a` -> `#fddb15`.

**Rebuilding the icons** (needs `resvg`; `iconutil` is on macOS):

```bash
cp assets/brand/irori-mark.svg packaging/app.irori.Irori.svg
mkdir -p /tmp/irori.iconset
for s in 16 32 128 256 512; do
  resvg -w $s -h $s assets/brand/irori-macos.svg /tmp/irori.iconset/icon_${s}x${s}.png
  resvg -w $((s*2)) -h $((s*2)) assets/brand/irori-macos.svg /tmp/irori.iconset/icon_${s}x${s}@2x.png
done
iconutil -c icns /tmp/irori.iconset -o packaging/irori.icns
rsvg-convert -w 512 -h 512 assets/brand/irori-discord.svg -o website/public/brand/irori-discord.png
```

`packaging/irori.ico` holds 32-bit BMP (DIB) frames of `irori-mark.svg` at 16, 24, 32, 48, 64 and 128 px, plus a PNG frame at 256 px (the standard Windows icon layout).

All of these were drawn for Irori from basic shapes; none is derived from another logo.

`stores/` is different: the marks of the stores, launchers and emulators Irori names,
copied unchanged from Simple Icons. They belong to their owners; `stores/NOTICE.md` lists
each one's source and licence.
