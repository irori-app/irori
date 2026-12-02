# Desktop Theming, Translucency, and Scaling

Platform-specific window translucency, compositor integration, wallpaper colour palettes, appearance files, system accent colours, and interface font/size scaling. See [PLATFORMS.md](PLATFORMS.md) for OS paths and packaging.

## Window translucency

Settings → Appearance → Translucency lets the desktop show through the title bar
and sidebar (Subtle), or the pages too (Strong). The blur is the system's, so
Irori draws exactly what it draws when opaque; only some colours carry alpha.

| Host | Backdrop | Automatic |
| --- | --- | --- |
| macOS | Native vibrancy (blur only, untinted) | On |
| Windows 11 22H2+ | Mica | On |
| Windows 10 / 11 21H2 | Acrylic (lags while dragging) | Off |
| Linux, compositor with `ext-background-effect-v1` blur | Compositor blur | On |
| Linux, KWin before 6.7 on Wayland | KWin blur (`org_kde_kwin_blur`) | On |
| Linux, KWin on X11 | KWin blur (`_KDE_NET_WM_BLUR_BEHIND_REGION`) | On |
| Linux, Hyprland without the protocol | Hyprland's own blur | On |
| Linux, anything else | See-through, no blur | Off |
| gamescope | None | Off |

On Linux, Irori asks the compositor what it can do instead of going by the
desktop's name (`irori_ui::glass`, logged at start as `desktop blur: …`). KWin
6.7 removed `org_kde_kwin_blur`, the only blur protocol GPUI speaks, so Irori
binds `ext-background-effect-v1` itself on GPUI's Wayland connection. A
compositor that has the protocol with its blur switched off counts as having no
blur, and a change takes effect at the next start. The blur region is the visible
window, without the margin client-side decorations keep for their shadow. KWin
6.7 measures it from the window geometry rather than the surface, so Irori
offsets it there; if KWin starts following the protocol, the blur will sit 20
pixels off and `irori_ui::glass` needs to stop.

| Desktop | True blur from Irori's request |
| --- | --- |
| KDE Plasma 6.7+ | Yes, unless the Blur desktop effect is off |
| KDE Plasma before 6.7, Wayland or X11 | Yes |
| GNOME 51+ | Yes |
| GNOME before 51 | No. Blur my Shell can blur applications by window class |
| Hyprland | Yes |
| niri 26.04+ | Yes |
| COSMIC 1.3+ | Yes |
| Sway | No |
| SwayFX | No request: set `blur enable`, which is off by default |
| X11 without KWin | No. picom and the like can add their own by window class |

Irori has been run on KDE Plasma 6.7 (Wayland, and X11 windows under its
Xwayland). The other rows come from each project's own documentation and source.

Automatic also does as the system asks: it stays opaque while macOS's Accessibility →
Display → “Reduce transparency” is on, while Windows' Personalization → Colors →
“Transparency effects” is off (`EnableTransparency`, read as `UISettings`'
`AdvancedEffectsEnabled`), and in Windows high contrast. Both signal their changes, so the
window follows at once. Subtle and Strong are the user asking Irori, and stay.

Where nothing blurs, Automatic stays opaque. Subtle and Strong still work
because a compositor's own rule may add blur (match the app id or window class
`irori`), but the surfaces keep more body, as sharp detail behind text is hard
to read.

gpui-kit paints the dim behind dialogs and sheets across the whole surface, which
on Linux includes that margin, whatever the translucency level. So Irori keeps the
theme's `overlay` colour transparent there and the shell paints the dim inside the
visible window (`irori_ui::theme::modal_dim`). A dialog stacked on another no
longer dims the one below it on Linux.

The window is opaque in Big Picture and fullscreen, where nothing behind it is
worth showing, which also spares the compositor the blur. Views take their
surface colours from `irori_ui::glass` (`chrome`, `page`, `solid_pages`) rather
than adding alpha themselves.

## Omarchy

On [Omarchy](https://omarchy.org), the default theme is the desktop's. Irori reads
`~/.local/state/omarchy/current/theme/colors.toml` (`~/.config/omarchy/current/theme`
on older versions), derives its surfaces from that palette, and follows
`omarchy-theme-set` while it runs, so third-party themes work without Irori knowing
them. Text and icons are held to Irori's contrast minimums, which terminal palettes
don't always meet.

Settings → Appearance → Theme shows this as “Omarchy (default)”. Picking any other
theme stops following Omarchy, and “Follow system” takes its light or dark mode from
the Omarchy theme. Forcing the mode the Omarchy theme isn't in shows Irori's own theme.

## COSMIC

In a COSMIC session (`XDG_CURRENT_DESKTOP` names it, whichever distribution this is),
the default theme is the desktop's. Irori reads the `com.system76.CosmicTheme.Dark`
and `.Light` files, one per field, from `~/.config/cosmic`, falling back field by field
to the system's defaults in `XDG_DATA_DIRS`, and only from the newest `vN` folder, as
the schema moves with COSMIC. `com.system76.CosmicTheme.Mode` says which is showing.
Irori uses COSMIC's surfaces, accent, status colours and corner radius, and follows
changes while it runs. Its files can stay behind on a machine that no longer runs
COSMIC, which is why the session decides rather than the files.

COSMIC's compositor offers blur whatever the user chose, so translucency set to
Automatic follows Settings → Desktop → Appearance → Frosted glass → Windows
(`frosted_windows`) instead, on and off while Irori runs. The title bar and sidebar
then take the opacity of COSMIC's own windows, from `transparent_background`, which
both Frost thickness and Glass opacity move, as far as Irori's text stays readable.
The blur itself is the compositor's. Subtle and Strong stay the user's own choice.

Settings → Appearance → Theme shows this as “COSMIC (default)”. Picking any other theme
stops following COSMIC, and “Follow system” takes its mode from COSMIC. Unlike Omarchy,
forcing the other mode shows COSMIC's theme for that mode. If the files can't be read,
as with a schema Irori doesn't know yet, Irori's own theme stays.

## KDE Plasma

In a Plasma session (`XDG_CURRENT_DESKTOP` names `KDE`, whichever distribution this is,
so also a Steam Deck's desktop mode, but not its Game Mode), the default theme is the
desktop's colour scheme. `kdeglobals` also exists wherever a KDE app has run, which is
why the session decides rather than the files.

Irori looks up each colour on its own, the first place holding it winning:

1. `kdeglobals` in the user's config folder, then in its `kdedefaults` folder, then in
   `XDG_CONFIG_DIRS`. Plasma 6.8 writes the whole scheme here at first login and when
   one is applied.
2. The scheme `[General] ColorScheme` names, as `color-schemes/<name>.colors` in the
   user's data folder and then `XDG_DATA_DIRS`. No name means `BreezeLight`: KConfig
   drops a value that equals its default, so that line is often absent. After a Global
   Theme change the name is only in `kdedefaults`.

Checked in a real Plasma 6.8 session on Wayland, with System Settings' Colors page:
schemes, custom accents, the wallpaper's accent and a return to the scheme's own.

Pages use `[Colors:View]`, and the sidebar, title bar and cards `[Colors:Window]`, as
KDE's own apps do. Popovers use `[Colors:Button]`. The accent is `[General] AccentColor`
when there is one, else the view's `DecorationFocus`. Both hold the colour the user
picked: Plasma changes `[Colors:Selection]` from it to keep selected text readable, so
that is only the last resort. Status colours are the view's
`ForegroundNegative`, `ForegroundPositive` and `ForegroundNeutral`. Whether the theme
is dark goes by the view's background, as schemes don't say. Corners are Irori's own,
near Breeze's: schemes hold no radius.

Irori watches `kdeglobals` and follows every change while it runs: another scheme, an
accent colour or another Global Theme, whose scheme name is only in `kdedefaults`.
Translucency is unaffected: it depends on the compositor, as in the table above.

Settings → Appearance → Theme shows this as “KDE Plasma (default)”. Picking any other
theme stops following Plasma, and “Follow system” takes its mode from the scheme.
Forcing the mode the scheme isn't in shows Irori's own theme. If no background, text or
accent colour can be found, Irori's own theme stays.

The Flatpak has a config folder of its own, so it reads `~/.config/kdeglobals` and
`~/.local/share/color-schemes` through its access to the home folder. That is enough,
as `kdeglobals` holds the colours from first login on. It can't see the host's
`/usr/share/color-schemes`, so a `kdeglobals` that only names a system scheme gets
Irori's own theme there.

## Wallpaper colours (pywal, wallust, matugen)

Settings → Appearance → “Use colors from pywal, wallust or matugen”
(`iroriUi.wallpaperColors`, off by default) makes the default theme of the colours
these tools take from the wallpaper, on every system, and wins over a followed
desktop's theme while it is on. It is off by default because the files stay behind
whether or not the user wants Irori themed. “Colors file”
(`iroriUi.wallpaperColorsFile`) names the file; a leading `~` is the home folder.

- **pywal**: left empty, Irori reads `colors.json` in `$PYWAL_CACHE_DIR`, else
  `~/.cache/wal`. Its `special` background and foreground make the surfaces and text,
  `color4` the accent and `color8` the dimmer text. The sixteen colours are hues of the
  wallpaper rather than a red that means danger, so warnings and errors keep Irori's
  colours. Whether the theme is dark goes by the background (`wal -l` makes it light).
- **wallust** writes the same file when its templates include pywal's `colors.json`:
  `wal = { template = 'wal/', target = '~/.cache/wal/', pywal = true }` in
  `wallust.toml`. Its own cache is named after each wallpaper and doesn't say which is
  current, so Irori doesn't read it.
- **matugen** writes only what its templates say, so pick the file one of them
  renders. Irori reads Material You roles (`surface`, `on_surface`,
  `on_surface_variant`, `primary`, `secondary`, `tertiary`, `error` and the
  `surface_container*` roles), either as flat keys or in `matugen … --json hex`'s own
  shapes (`colors.primary.dark`, and matugen 2's `colors.dark.primary`), so
  `matugen image … --json hex > ~/.cache/matugen/irori.json` works too. A file with both
  modes gives Irori a light and a dark theme, and its `mode` decides which shows. A
  template, in `~/.config/matugen/config.toml`:

  ```toml
  [templates.irori]
  input_path = '~/.config/matugen/templates/irori.json'
  output_path = '~/.cache/matugen/irori.json'
  ```

  with `~/.config/matugen/templates/irori.json`:

  ```json
  {
    "primary": "{{colors.primary.default.hex}}",
    "secondary": "{{colors.secondary.default.hex}}",
    "tertiary": "{{colors.tertiary.default.hex}}",
    "error": "{{colors.error.default.hex}}",
    "surface": "{{colors.surface.default.hex}}",
    "on_surface": "{{colors.on_surface.default.hex}}",
    "on_surface_variant": "{{colors.on_surface_variant.default.hex}}",
    "surface_container_low": "{{colors.surface_container_low.default.hex}}",
    "surface_container": "{{colors.surface_container.default.hex}}",
    "surface_container_high": "{{colors.surface_container_high.default.hex}}",
    "surface_container_highest": "{{colors.surface_container_highest.default.hex}}"
  }
  ```

  Only `surface`, `on_surface` and `primary` are needed; Irori derives what is missing.

The tools write by renaming, so Irori watches the file's folder (or the one above,
until the tool first makes it), waits for writes to settle and re-themes only when the
colours changed. Nothing polls. Text and icons are held to Irori's contrast minimums.
Settings → Appearance → Theme shows this as “Wallpaper colors (default)”; picking any
other theme stops following them, and “Follow system” takes its mode from them.

## Appearance file

`appearance.json` in Irori's configuration folder (the Settings/credentials row of
[Paths and desktop behavior](PLATFORMS.md#paths-and-desktop-behavior), so
`~/.config/irori/appearance.json` on Linux) lays a theme's keys over whichever theme
shows: a picked one, the desktop's, the wallpaper's or Irori's own, on every system.
The keys are those of a theme in `assets/themes/*.json` (`colors`, `radius`,
`radius.lg`, `shadow`, `font.family`…); keys at the top apply in both modes, and
`light` and `dark` objects hold what applies in one. `name` and `mode` stay the theme's
own, and `null` keeps the theme's value.

```json
{
  "radius": 4,
  "colors": { "primary.background": "#e0457b", "ring": "#e0457b" },
  "dark": { "colors": { "background": "#101014" } }
}
```

Irori watches the file (`notify`, no polling) and applies a save once the file has been
still for 200 ms, so an editor's truncate-and-write never shows half a theme. A file it
can't use (bad JSON, a key no theme has, a colour that doesn't parse, more than 1 MiB)
changes nothing: the look stays as it was and a notice names the mistake, once per
mistake. Removing or emptying the file takes the overrides away. Windows high contrast
replaces every theme and is never overridden; a picked accent colour is applied first,
so the file's colours win over it. `irori_ui::appearance` reads and follows it.

## System accent colour

Wherever Irori doesn't follow a desktop's whole theme, macOS and Windows included, the
default theme stays Irori's own, in the system's accent colour. Settings → Appearance →
“Use the system accent color” (`iroriUi.systemAccent`, on by default) turns this off.

An accent the user picks in Settings → Appearance → Accent color (`iroriUi.accentColor`)
wins over the system's and a followed desktop's, and tints whichever theme shows, a picked
one included, held legible the same way. Clearing it hands the accent back. Windows high
contrast keeps its own colours.

### Linux

On a Linux desktop whose whole theme Irori doesn't follow, the default theme stays
Irori's own, in the desktop's accent colour. Irori asks the XDG settings portal for
`accent-color` in `org.freedesktop.appearance`, a single source, so no desktop's files
are read. Support comes from the desktop's portal backend:

| Desktop | Backend | `accent-color` |
| --- | --- | --- |
| GNOME 47+ | `xdg-desktop-portal-gnome` 47 | Yes. GNOME 46 has no accent setting |
| KDE Plasma | `xdg-desktop-portal-kde` 5.27.8+ | Yes, though Irori follows its whole theme instead |
| COSMIC | `xdg-desktop-portal-cosmic` | Yes, though Irori follows its whole theme instead |
| Cinnamon, MATE, Xfce | `xdg-desktop-portal-xapp` 1.1.1+ | Yes |
| Anything falling back to `xdg-desktop-portal-gtk` | | No |
| Hyprland, Sway and other wlroots compositors | `-hyprland`, `-wlr` | No: these have no settings portal, and rely on the fallback above |

Without an answer Irori's own orange stays, and a missing portal costs nothing. The
specification has values out of range mean “unset”, and they count as no accent.

A desktop's theme, where Irori follows one, already has its accent, so the portal isn't
asked then. If such a theme can't be read, as with a COSMIC schema Irori doesn't know
yet, the portal's accent still applies. Settings → Appearance → Theme keeps calling this
“Irori (default)”. Picking any theme, Irori Night and Irori Day included, shows it as it is.

Only what Irori paints in its own accent changes: buttons, links, focus rings, the caret,
selections, progress and the hover tint. A desktop's accent is made for its own surfaces
and can be anything (a Plasma selection colour may be near black), so Irori holds it to
3:1 on its surfaces where it fills or marks things and 4.5:1 where it writes, and an
accent that already reads stays exactly as the desktop has it.

Irori listens for the portal's `SettingChanged` signal, so changes show while it runs and
nothing polls. The first window waits up to 100 ms for the answer, so a portal that is
still starting can't hold Irori up; its answer then applies once it comes.

### macOS

Irori reads `NSColor.controlAccentColor` and the highlight colour,
`selectedTextBackgroundColor`, from System Settings → Appearance. Both are dynamic, so
each is resolved once in a light and once in a dark appearance (the high-contrast
appearances while “Increase contrast” is on), and Irori's light and dark themes each get
their own. Multicolour gives the system blue, as it does to Apple's apps, and Graphite
grey. The highlight colour becomes the selection colour where Irori's text reads on it;
selections are painted under the text, as in AppKit.

AppKit posts `NSSystemColorsDidChangeNotification` when either colour changes and
`NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification` when a display option does.
Irori observes both on the main thread, so nothing runs between changes.

### Windows

Irori reads the accent from `UISettings.GetColorValue(Accent)` together with Windows' own
shades of it, `AccentLight1–3` for dark themes and `AccentDark1–3` for light ones, and uses
the first of them that reads as text on Irori's surfaces: Windows makes its shades for
this, so the result looks like Windows' own apps (light blue buttons on dark, deep blue on
light). If none reads, the closest is held legible like any accent.

`UISettings.ColorValuesChanged`, `UISettings.AdvancedEffectsEnabledChanged` and
`AccessibilitySettings.HighContrastChanged` signal changes on a thread of Windows' own, so
nothing of Irori's waits between them. “Show accent color on title bars” isn't followed:
Irori draws its own title bar in the theme's chrome colour.

### Accessibility

What the system asks for accessibility applies to every theme, including one the user
picked, since it is about being able to see Irori at all:

| Setting | Effect |
| --- | --- |
| macOS “Increase contrast” | Borders and dividers held to 3:1 on every surface; accents resolved in the high-contrast appearance |
| macOS “Reduce transparency” | Automatic translucency stays opaque |
| Windows high contrast (any contrast theme) | The theme is made of the system's colours (`Window`, `WindowText`, `Highlight`, `HighlightText`, `Hotlight`, `GrayText`, `ButtonFace`, `ButtonText`), with borders in the text colour; the mode follows the contrast theme |
| Windows “Transparency effects” off | Automatic translucency stays opaque |
| Any of these transparency settings, or COSMIC's frosted windows off | The library's background picture stays off |

Status colours in a high-contrast theme are Windows' console colours, held legible on the
contrast theme's window colour like any status colour.

## Interface typography and scaling

### Interface font

The font list is the system's: fontconfig on Linux, Core Text on macOS and DirectWrite on
Windows, read once a session, so a font installed while Irori runs shows up after a
restart. Manrope, Irori's own, is always first. A picked font that is later uninstalled
falls back to Manrope.

### Interface size

Settings → Appearance → Interface size (`iroriUi.fontSize`, 75 to 150 %) scales text,
spacing and controls together, as do <kbd>Ctrl</kbd> and <kbd>+</kbd>, <kbd>−</kbd> or
<kbd>0</kbd> (<kbd>Cmd</kbd> on macOS, where the View menu has them too) and the command
palette. The display's own scale needs nothing: GPUI draws at it. On top of the size the
user picks, Irori follows the system's text size, live as it changes:

| | Source |
| --- | --- |
| Linux | `org.gnome.desktop.interface` `text-scaling-factor` through the XDG settings portal (GNOME's Large text and text scaling); without it, `GDK_DPI_SCALE` |
| macOS | None: macOS has no text size for apps |
| Windows | Settings → Accessibility → Text size (`UISettings::TextScaleFactor`) |

Factors outside 0.5 to 3 are ignored. Big Picture's own size multiplies on top.
