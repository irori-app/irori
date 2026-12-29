//! Themes: Irori's own light/dark pair plus a few bundled community themes,
//! applied from the user's [`UiPrefs`].
//!
//! Each bundled file is a family (Catppuccin, Gruvbox...). The user picks one
//! theme; the other colour mode uses its sibling in the same family (Latte ↔
//! Mocha), or Irori's own theme when the family has none, so following the
//! system never drops the user back to an unrelated look.
//!
//! On COSMIC, KDE Plasma and Omarchy the default theme is the desktop's own (see
//! [`crate::cosmic`], [`crate::kde`] and [`crate::omarchy`]), and Irori follows
//! it as the user switches. Elsewhere, macOS and Windows included, the default
//! is Irori's own in the system's accent colour, where the system has one (see
//! [`crate::desktop_accent`]). With `iroriUi.wallpaperColors` on, the colours
//! pywal, wallust or matugen made from the wallpaper (see [`crate::wallpaper`])
//! are the default instead, on any system. A theme the user picked wins.
//!
//! What the system asks for accessibility applies to every theme, a picked one
//! included: stronger borders for more contrast, a solid window for less
//! transparency, and on Windows the high-contrast colours instead of any theme.
//!
//! An accent colour the user picks replaces the accent of whichever theme
//! shows, the desktop's included, held legible on its surfaces the way the
//! system's accent is. The interface typeface is Manrope unless the user picks
//! another installed family.
//!
//! Last, the user's `appearance.json` (see [`crate::appearance`]) is laid over
//! whichever theme shows, and followed as it is saved.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Global, Hsla, Pixels, Rgba, SharedString, Task, Window, WindowAppearance, px};
use irori_core::ThemeHudColors;
use irori_core::settings::{ThemePreference, UiPrefs};
use tokio::runtime::Runtime;

use crate::desktop_accent::{Accent, ContrastColors, SystemColors};
pub use crate::desktop_theme::Desktop;
use crate::desktop_theme::{DesktopThemes, Frost, accented, high_contrast, system_accented};
use crate::style::{ICON_CONTRAST, TEXT_CONTRAST, contrast, legible_towards};
use crate::{appearance, cosmic, desktop_accent, kde, omarchy, wallpaper};

pub const DEFAULT_DARK: &str = "Irori Night";
pub const DEFAULT_LIGHT: &str = "Irori Day";

pub use irori_ui_kit::style::UiColors;

const BUNDLE_MAGIC: &[u8; 4] = b"IRB1";

const BUNDLED_THEMES_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/assets/themes.zst"));
const BUNDLED_FONTS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/assets/fonts.zst"));

/// Decompress a `crates/ui/build.rs` `IRB1` Zstandard bundle into all entries.
pub(crate) fn unpack_zstd_bundle(compressed: &[u8]) -> Option<Vec<Vec<u8>>> {
    let raw = zstd::stream::decode_all(compressed).ok()?;
    let rest = raw.strip_prefix(BUNDLE_MAGIC)?;
    let count_bytes: [u8; 4] = rest.get(..4)?.try_into().ok()?;
    let count = u32::from_le_bytes(count_bytes) as usize;
    let mut out = Vec::with_capacity(count);
    let mut off = 4usize;
    for _ in 0..count {
        let len_bytes: [u8; 4] = rest.get(off..off.checked_add(4)?)?.try_into().ok()?;
        off = off.checked_add(4)?;
        let len = u32::from_le_bytes(len_bytes) as usize;
        let end = off.checked_add(len)?;
        out.push(rest.get(off..end)?.to_vec());
        off = end;
    }
    Some(out)
}

/// Decompress a `crates/ui/build.rs` `IRB1` Zstandard bundle and copy only
/// entry `target_idx`, dropping the transient buffer before returning.
pub(crate) fn unpack_zstd_bundle_at(compressed: &[u8], target_idx: usize) -> Option<Vec<u8>> {
    let raw = zstd::stream::decode_all(compressed).ok()?;
    let rest = raw.strip_prefix(BUNDLE_MAGIC)?;
    let count_bytes: [u8; 4] = rest.get(..4)?.try_into().ok()?;
    let count = u32::from_le_bytes(count_bytes) as usize;
    if target_idx >= count {
        return None;
    }
    let mut off = 4usize;
    for idx in 0..=target_idx {
        let len_bytes: [u8; 4] = rest.get(off..off.checked_add(4)?)?.try_into().ok()?;
        off = off.checked_add(4)?;
        let len = u32::from_le_bytes(len_bytes) as usize;
        let end = off.checked_add(len)?;
        if idx == target_idx {
            return Some(rest.get(off..end)?.to_vec());
        }
        off = end;
    }
    None
}

fn bundled_themes() -> Vec<String> {
    let Some(entries) = unpack_zstd_bundle(BUNDLED_THEMES_ZST) else {
        tracing::warn!("could not decompress bundled themes");
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|bytes| match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(e) => {
                tracing::warn!("bundled theme is not UTF-8: {e}");
                None
            }
        })
        .collect()
}

/// How long a desktop's theme files have to stay still before Irori reads
/// them: a switch writes them in several steps.
const DESKTOP_SETTLE: Duration = Duration::from_millis(200);

/// The longest the first window waits for the desktop's accent colour. A running
/// portal answers in well under this, and a slow one mustn't hold Irori back:
/// its answer then arrives while Irori runs, like any change.
const ACCENT_WAIT: Duration = Duration::from_millis(100);

/// Irori's typeface (Manrope, SIL Open Font License), used by every theme.
pub const FONT_FAMILY: &str = "Manrope";

/// Irori's monospace typeface (Noto Sans Mono, SIL Open Font License) for
/// keyboard hints, tabular figures, and logs.
pub const MONO_FONT_FAMILY: &str = "Noto Sans Mono";

/// Decompress Irori's bundled font files on demand (for startup registration
/// and off-window rendering such as shareable cards).
pub fn bundled_fonts() -> Vec<Vec<u8>> {
    match unpack_zstd_bundle(BUNDLED_FONTS_ZST) {
        Some(fonts) => fonts,
        None => {
            tracing::warn!("could not decompress bundled fonts");
            Vec::new()
        }
    }
}

/// The bundled themes by family, in file order.
#[derive(Default)]
struct Families(Vec<FamilyEntry>);

struct FamilyEntry {
    name: SharedString,
    members: Vec<(SharedString, bool)>,
}

impl Global for Families {}

/// Visual palette sample of one theme variant for the Appearance theme gallery.
#[derive(Clone, Debug)]
pub struct ThemeVariantPreview {
    /// Registry theme name (`""` for the default/desktop theme).
    pub name: SharedString,
    /// Short label within the family (for example `"Mocha"` or `"Night"`).
    pub short_label: SharedString,
    pub dark: bool,
    pub background: Hsla,
    pub secondary: Hsla,
    pub primary: Hsla,
    pub border: Hsla,
}

/// One theme family shown as a card in the Appearance theme gallery.
#[derive(Clone, Debug)]
pub struct ThemeFamilyPreview {
    pub name: SharedString,
    pub variants: Vec<ThemeVariantPreview>,
}

/// The desktop's theme, while Irori runs on a desktop it follows. It lives here
/// rather than in the theme registry because the registry never replaces a
/// theme it has.
struct DesktopTheme {
    desktop: Desktop,
    light: Option<Rc<ThemeConfig>>,
    dark: Option<Rc<ThemeConfig>>,
    is_dark: bool,
    frost: Option<Frost>,
    revision: u64,
}

impl Global for DesktopTheme {}

/// The wallpaper's colours, while the user has them on and the file has
/// them. They win over a desktop's theme, which stays for when they are off.
struct WallpaperTheme(DesktopTheme);

impl Global for WallpaperTheme {}

/// The colours file being followed, and the task following it, which stops
/// when dropped.
struct WallpaperFollow {
    file: Option<PathBuf>,
    _task: Option<Task<()>>,
}

impl Global for WallpaperFollow {}

/// The last revision the wallpaper's colours had.
struct WallpaperRevision(u64);

impl Global for WallpaperRevision {}

/// Irori's own themes in the system's accent colour. Like [`DesktopTheme`] they
/// stay out of the registry, and they keep their names: to the user they are
/// the default theme, and "Irori Night" in the list is the untinted one.
struct DesktopAccent {
    /// The system's accents for light and dark themes they were made from.
    from: (Option<Accent>, Option<Accent>),
    light: Option<Rc<ThemeConfig>>,
    dark: Option<Rc<ThemeConfig>>,
    revision: u64,
}

impl Global for DesktopAccent {}

/// What the system asks of every theme for accessibility.
#[derive(Default)]
struct SystemLook {
    more_contrast: bool,
    transparency: Option<bool>,
    /// The system's high-contrast colours, and the theme made of them.
    high_contrast: Option<(ContrastColors, Rc<ThemeConfig>)>,
    revision: u64,
}

impl Global for SystemLook {}

/// What [`apply`] last applied, so a call that changes nothing costs nothing
/// and one that only resizes the interface skips re-theming.
#[derive(Clone, PartialEq)]
struct Applied {
    light: SharedString,
    dark: SharedString,
    is_dark: bool,
    font_size: u32,
    desktop_size: u32,
    panel: crate::surface::PanelStyle,
    /// The desktop's theme keeps its name when its colours change.
    desktop: u64,
    /// So do the wallpaper's. Zero while they aren't there.
    wallpaper: u64,
    /// So does Irori's own when the accent changes, and tinted or not. Zero
    /// while the accent isn't showing, so a picked theme ignores its changes.
    accent: u64,
    /// What the system asks for accessibility, which every theme follows.
    system: u64,
    /// The accent the user picked, if any.
    picked_accent: Option<u32>,
    font_family: SharedString,
    /// The user's appearance file, by revision. Zero while there is none.
    appearance: u64,
    /// Active desktop pack revision (0 when suppressed or inactive).
    pack: u64,
}

impl Global for Applied {}
impl Applied {
    fn size(&self, cx: &App) -> f32 {
        let bits = if zoom(cx).is_some() {
            self.font_size
        } else {
            self.desktop_size
        };
        f32::from_bits(bits) * scale(cx)
    }
    fn panel_for(&self, cx: &App) -> crate::surface::PanelStyle {
        if zoom(cx).is_none() {
            self.panel
        } else {
            Default::default()
        }
    }
}

/// The font families installed, read once: the system's list doesn't change
/// while Irori runs often enough to be worth watching.
struct FontNames(Rc<[SharedString]>);

impl Global for FontNames {}

/// Every font family the interface can use, sorted, Manrope included.
pub fn font_names(cx: &mut App) -> Rc<[SharedString]> {
    if let Some(names) = cx.try_global::<FontNames>() {
        return names.0.clone();
    }
    let mut names: Vec<SharedString> = cx
        .text_system()
        .all_font_names()
        .into_iter()
        // Families whose names start with a dot are the system's private ones.
        .filter(|name| !name.starts_with('.'))
        .map(SharedString::from)
        .collect();
    // Irori loads Manrope itself; not every platform lists added fonts.
    if !names.iter().any(|name| name.as_ref() == FONT_FAMILY) {
        names.push(FONT_FAMILY.into());
        names.sort();
    }
    let names: Rc<[SharedString]> = names.into();
    cx.set_global(FontNames(names.clone()));
    names
}

/// The typeface `prefs` ask for: the picked family while it is installed,
/// else Manrope.
fn font_family(prefs: &UiPrefs, cx: &mut App) -> SharedString {
    let picked = prefs.font_family.trim();
    if picked.is_empty() || picked == FONT_FAMILY {
        return FONT_FAMILY.into();
    }
    if font_names(cx).iter().any(|name| name.as_ref() == picked) {
        SharedString::from(picked.to_string())
    } else {
        FONT_FAMILY.into()
    }
}

/// Whether the system or a followed desktop asks windows not to be
/// see-through ("Reduce transparency", "Transparency effects" off, COSMIC's
/// frosted windows off). Pictures behind content stay off then too.
pub fn reduce_transparency(cx: &App) -> bool {
    desktop_frost(cx).is_some_and(|frost| !frost.on) || system_contrast(cx)
}

pub fn system_contrast(cx: &App) -> bool {
    cx.try_global::<SystemLook>()
        .is_some_and(|s| s.more_contrast || s.high_contrast.is_some())
}

/// Base scale multiplier for desktop mode so the default 100% interface size
/// renders at 18 px (the previous 112% step) without shifting saved JSON prefs.
pub const DESKTOP_INTERFACE_SCALE: f32 = 1.125;

/// Extra zoom while a screen asks for its own scale (Big Picture on a TV).
/// `None` means desktop mode, which applies [`DESKTOP_INTERFACE_SCALE`].
#[derive(Clone, Copy, PartialEq)]
struct Zoom(Option<f32>);

impl Global for Zoom {}

fn zoom(cx: &App) -> Option<f32> {
    cx.try_global::<Zoom>().and_then(|z| z.0)
}

/// A step of Ctrl/Cmd and +, minus or 0 through the interface sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeStep {
    Larger,
    Smaller,
    /// Back to the default size (which the system's text size still scales).
    Reset,
}

/// The interface sizes (`iroriUi.fontSize`, in px) the keys step through:
/// about a tenth apart, within the 75 to 150 % the setting allows.
const INTERFACE_SIZES: [f32; 9] = [12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 20.0, 22.0, 24.0];

/// The interface size after `step` from `current`. A size between two steps
/// (set with the slider) moves to the next one in that direction; the ends
/// stay where they are.
pub fn interface_size_step(current: f32, step: SizeStep) -> f32 {
    match step {
        SizeStep::Reset => UiPrefs::default().font_size,
        SizeStep::Larger => INTERFACE_SIZES
            .into_iter()
            .find(|s| *s > current + 0.01)
            .unwrap_or(current.max(INTERFACE_SIZES[INTERFACE_SIZES.len() - 1])),
        SizeStep::Smaller => INTERFACE_SIZES
            .into_iter()
            .rev()
            .find(|s| *s < current - 0.01)
            .unwrap_or(current.min(INTERFACE_SIZES[0])),
    }
}

/// Make the whole interface larger, smaller or its default size, as the
/// Appearance settings' interface size does.
pub fn change_interface_size(step: SizeStep, cx: &mut App) {
    let settings = &crate::backend(cx).settings;
    let app = settings.app();
    let current = app.ui.font_size;
    let effective = cx
        .try_global::<Applied>()
        .filter(|_| zoom(cx).is_none())
        .map_or(current, |a| f32::from_bits(a.desktop_size));
    let next = interface_size_step(effective, step);
    if next != current || app.ui.pack_layout.typography {
        settings.update_app(|s| {
            s.ui.font_size = next;
            s.ui.pack_layout.typography = false;
        });
    }
}

/// The system's text size ([`crate::text_scale`]). Absent means 1.
#[derive(Clone, Copy, PartialEq)]
struct TextScale(f32);

impl Global for TextScale {}

/// What the interface size is multiplied by: either the screen's own zoom
/// (Big Picture) or [`DESKTOP_INTERFACE_SCALE`] on desktop, times the system's
/// text size.
fn scale(cx: &App) -> f32 {
    let base = zoom(cx).unwrap_or(DESKTOP_INTERFACE_SCALE);
    base * text_scale(cx)
}

fn text_scale(cx: &App) -> f32 {
    cx.try_global::<TextScale>().map_or(1.0, |s| s.0)
}

/// The applied interface size including system text scaling, before the
/// desktop or Big Picture zoom. A separate surface can use its own zoom.
pub fn unzoomed_font_size(cx: &App) -> Option<Pixels> {
    let applied = cx.try_global::<Applied>()?;
    Some(px(f32::from_bits(applied.font_size) * text_scale(cx)))
}

/// Project an unsaved theme at the destination's scale, even when Studio
/// is open on a different surface. Apply system text scaling after typography.
pub fn preview_rem(big_screen: bool, typography: f32, cx: &App) -> Option<f32> {
    let base = f32::from_bits(cx.try_global::<Applied>()?.font_size);
    let rem = if big_screen {
        base
    } else {
        (base * typography).clamp(12., 24.) * DESKTOP_INTERFACE_SCALE
    };
    Some(rem * text_scale(cx))
}

/// Target notification card width in rems (matching `gpui-component`'s 382 px
/// default at 16 px = 23.875 rem) so toasts scale proportionally with font size
/// and system text scaling instead of staying stuck at 382 px.
const NOTIFICATION_WIDTH_REMS: f32 = 24.0;
const MIN_NOTIFICATION_WIDTH: f32 = 382.0;
const MAX_NOTIFICATION_WIDTH: f32 = 560.0;

pub(crate) fn notification_width(font_size: f32) -> Pixels {
    px((font_size * NOTIFICATION_WIDTH_REMS).clamp(MIN_NOTIFICATION_WIDTH, MAX_NOTIFICATION_WIDTH))
}

fn apply_font_size(theme: &mut Theme, size: f32) {
    theme.font_size = px(size);
    theme.notification.width = notification_width(size);
}

/// Resize the interface for the size the user picked times [`scale`].
fn rescale(cx: &mut App) {
    let Some(applied) = cx.try_global::<Applied>() else {
        return;
    };
    let size = applied.size(cx);
    applied.panel_for(cx).apply(cx);
    Theme::update(cx, |theme| apply_font_size(theme, size));
    cx.refresh_windows();
}

/// Scale the interface by the system's text size, now and as it changes.
fn set_text_scale(factor: f32, cx: &mut App) {
    if cx.try_global::<TextScale>().map_or(1.0, |s| s.0) == factor {
        return;
    }
    cx.set_global(TextScale(factor));
    rescale(cx);
}

/// Follow the system's text size. The first read waits as the accent's does,
/// so the first window has the right size.
pub(crate) fn follow_text_scale(cx: &mut App) {
    let backend = crate::backend(cx);
    let Some(mut changes) = crate::text_scale::watch(&backend) else {
        return;
    };
    let first = changes.try_recv().ok().or_else(|| {
        backend
            .runtime()
            .block_on(async { tokio::time::timeout(ACCENT_WAIT, changes.next()).await })
            .ok()
            .flatten()
    });
    if let Some(factor) = first {
        set_text_scale(factor, cx);
    }
    cx.spawn(async move |cx| {
        while let Some(mut factor) = changes.next().await {
            cx.background_executor().timer(DESKTOP_SETTLE).await;
            while let Ok(newer) = changes.try_recv() {
                factor = newer;
            }
            cx.update(|cx| set_text_scale(factor, cx));
        }
    })
    .detach();
}

/// Scale the whole interface by `zoom` on top of the interface size the user
/// picked, bypassing [`DESKTOP_INTERFACE_SCALE`]. Big Picture sets `Some(...)`
/// while it shows and resets to `None` (desktop mode) when it closes.
pub fn set_zoom(zoom: Option<f32>, cx: &mut App) {
    let zoom = zoom.map(|z| z.clamp(0.5, 3.0));
    if self::zoom(cx) == zoom {
        return;
    }
    cx.set_global(Zoom(zoom));
    rescale(cx);
}

pub(crate) fn install(cx: &mut App) {
    let fonts = bundled_fonts()
        .into_iter()
        .map(std::borrow::Cow::Owned)
        .collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        tracing::warn!("loading Irori's fonts: {e:#}");
    }
    let mut families = Families::default();
    let registry = ThemeRegistry::global_mut(cx);
    for json in bundled_themes() {
        if let Err(e) = registry.load_themes_from_str(&json) {
            tracing::warn!("loading bundled theme: {e:#}");
        }
        families.0.push(family_members(&json));
    }
    cx.set_global(families);
    irori_ui_kit::set_reduce_transparency_provider(reduce_transparency, cx);
}

/// Use the desktop's theme as the default on a desktop Irori follows, and keep
/// up with it. COSMIC and Plasma go first because they are the session running
/// now, while Omarchy's files stay on disk whatever session is.
pub(crate) fn follow_desktop(cx: &mut App) {
    if cosmic::running() {
        follow(
            Desktop::Cosmic,
            cosmic::read,
            cosmic::themes,
            cosmic::watch(),
            cx,
        );
    } else if kde::running() {
        follow(Desktop::Kde, kde::read, kde::themes, kde::watch(), cx);
    } else {
        follow(
            Desktop::Omarchy,
            omarchy::read,
            |text: &String| omarchy::themes(text),
            omarchy::watch(),
            cx,
        );
    }
    // A desktop Irori follows has its accent in its theme already.
    if !cx.has_global::<DesktopTheme>() {
        follow_accent(cx);
    }
}

/// Tint the default theme with the system's accent colour, take what it asks
/// for accessibility, and keep up with both. The wait is on the UI thread for
/// the reason [`follow`]'s first read is, and it is bounded because the portal,
/// unlike a file, may take its time to start.
fn follow_accent(cx: &mut App) {
    let backend = crate::backend(cx);
    let Some(mut changes) = desktop_accent::watch(&backend) else {
        return;
    };
    if let Some(colors) = first_accent(&mut changes, backend.runtime()) {
        set_accent(&colors, cx);
        set_system(&colors, cx);
    }
    cx.spawn(async move |cx| {
        while let Some(mut colors) = changes.next().await {
            // A colour picker can send a change per step of a drag.
            cx.background_executor().timer(DESKTOP_SETTLE).await;
            while let Ok(newer) = changes.try_recv() {
                colors = newer;
            }
            cx.update(|cx| {
                let accent = set_accent(&colors, cx);
                let system = set_system(&colors, cx);
                if accent || system {
                    let prefs = crate::backend(cx).settings.app().ui.clone();
                    apply(&prefs, None, cx);
                }
                if system {
                    // The shell works out the window's translucency when
                    // settings change, and the system's say in it may have.
                    let settings = crate::models(cx).settings.clone();
                    settings.update(cx, |_, cx| cx.notify());
                }
            });
        }
    })
    .detach();
}

/// The colours, if they come within [`ACCENT_WAIT`]. Whatever is later stays in
/// `changes`. The timer needs the runtime, so it has to start inside it.
fn first_accent(changes: &mut desktop_accent::Changes, runtime: &Runtime) -> Option<SystemColors> {
    runtime
        .block_on(async { tokio::time::timeout(ACCENT_WAIT, changes.next()).await })
        .ok()
        .flatten()
}

/// Tint Irori's themes with the system's accents, or stop. False if they were
/// the accents already.
fn set_accent(colors: &SystemColors, cx: &mut App) -> bool {
    let from = (colors.light.clone(), colors.dark.clone());
    let current = cx.try_global::<DesktopAccent>();
    if current.map_or((None, None), |a| a.from.clone()) == from {
        return false;
    }
    let revision = current.map_or(0, |a| a.revision) + 1;
    let tinted = |name: &str, accent: &Option<Accent>| {
        let base = registered(name, cx)?;
        system_accented(&base, accent.as_ref()?).map(Rc::new)
    };
    let (light, dark) = (
        tinted(DEFAULT_LIGHT, &from.0),
        tinted(DEFAULT_DARK, &from.1),
    );
    cx.set_global(DesktopAccent {
        from,
        light,
        dark,
        revision,
    });
    true
}

/// Take what the system asks for accessibility. False if nothing changed.
fn set_system(colors: &SystemColors, cx: &mut App) -> bool {
    let current = cx.try_global::<SystemLook>();
    let had = current.map_or((false, None, None), |look| {
        let contrast = look.high_contrast.as_ref().map(|(c, _)| *c);
        (look.more_contrast, look.transparency, contrast)
    });
    if had
        == (
            colors.more_contrast,
            colors.transparency,
            colors.high_contrast,
        )
    {
        return false;
    }
    let revision = current.map_or(0, |look| look.revision) + 1;
    let high_contrast = colors
        .high_contrast
        .and_then(|system| Some((system, Rc::new(high_contrast(&system)?))));
    cx.set_global(SystemLook {
        more_contrast: colors.more_contrast,
        transparency: colors.transparency,
        high_contrast,
        revision,
    });
    true
}

/// The theme of the system's high-contrast colours, while it is in high
/// contrast.
fn high_contrast_theme(cx: &App) -> Option<Rc<ThemeConfig>> {
    let (_, theme) = cx.try_global::<SystemLook>()?.high_contrast.as_ref()?;
    Some(theme.clone())
}

/// The first read is on the UI thread, before any window exists to wait for
/// it, so the first frame already has the right colours.
fn follow<T: PartialEq + Send + 'static>(
    desktop: Desktop,
    read: fn() -> Option<T>,
    themes: impl Fn(&T) -> Option<DesktopThemes> + 'static,
    watch: Option<(
        irori_core::fs_watch::WatchGuard,
        mpsc::UnboundedReceiver<()>,
    )>,
    cx: &mut App,
) {
    let mut shown = read();
    if let Some(found) = shown.as_ref().and_then(&themes) {
        set_desktop(desktop, found, cx);
    }
    let Some((watcher, mut changes)) = watch else {
        return;
    };
    cx.spawn(async move |cx| {
        let _watcher = watcher;
        while changes.next().await.is_some() {
            cx.background_executor().timer(DESKTOP_SETTLE).await;
            while changes.try_recv().is_ok() {}
            let files = cx.background_executor().spawn(async move { read() }).await;
            // Between two steps of a switch there may be no theme at all; the
            // next step wakes this up again.
            if files.is_none() || files == shown {
                continue;
            }
            let Some(found) = files.as_ref().and_then(&themes) else {
                tracing::warn!("the desktop's theme has no usable colours");
                continue;
            };
            shown = files;
            cx.update(|cx| {
                set_desktop(desktop, found, cx);
                let prefs = crate::backend(cx).settings.app().ui.clone();
                apply(&prefs, None, cx);
                // The shell works out the window's translucency when settings
                // change, and the desktop's say in that may have changed.
                let settings = crate::models(cx).settings.clone();
                settings.update(cx, |_, cx| cx.notify());
            });
        }
    })
    .detach();
}

fn set_desktop(desktop: Desktop, themes: DesktopThemes, cx: &mut App) {
    let revision = cx.try_global::<DesktopTheme>().map_or(0, |d| d.revision) + 1;
    cx.set_global(DesktopTheme {
        desktop,
        light: themes.light.map(Rc::new),
        dark: themes.dark.map(Rc::new),
        is_dark: themes.is_dark,
        frost: themes.frost,
        revision,
    });
}

/// What the desktop wants of see-through windows, on one that has a setting:
/// a followed desktop's own, else the system's ("Reduce transparency" on
/// macOS, "Transparency effects" on Windows).
pub(crate) fn desktop_frost(cx: &App) -> Option<Frost> {
    if let Some(frost) = cx.try_global::<DesktopTheme>().and_then(|d| d.frost) {
        return Some(frost);
    }
    let on = cx.try_global::<SystemLook>()?.transparency?;
    Some(Frost { on, opacity: None })
}

/// The desktop whose theme is the default one, if Irori follows one here:
/// [`Desktop::Wallpaper`] while the wallpaper's colours are.
pub fn followed_desktop(cx: &App) -> Option<Desktop> {
    shown_desktop(cx).map(|d| d.desktop)
}

/// The theme that is the default one in place of Irori's: the wallpaper's,
/// else the desktop's.
fn shown_desktop(cx: &App) -> Option<&DesktopTheme> {
    cx.try_global::<WallpaperTheme>()
        .map(|w| &w.0)
        .or_else(|| cx.try_global::<DesktopTheme>())
}

/// Use the wallpaper's colours as the default theme while
/// `iroriUi.wallpaperColors` is on, and follow the file it names as the tool
/// rewrites it and as the settings change. Call once models exist.
pub(crate) fn follow_wallpaper(cx: &mut App) {
    let prefs = crate::backend(cx).settings.app().ui.clone();
    sync_wallpaper(&prefs, true, cx);
    let settings = crate::models(cx).settings.clone();
    cx.observe(&settings, |settings, cx| {
        let prefs = settings.read(cx).app.ui.clone();
        sync_wallpaper(&prefs, false, cx);
    })
    .detach();
}

/// The colours file `prefs` ask to follow, if any.
fn wallpaper_file(prefs: &UiPrefs) -> Option<PathBuf> {
    prefs
        .wallpaper_colors
        .then(|| wallpaper::resolve(&prefs.wallpaper_colors_file))
        .flatten()
}

/// Start or stop following the colours file, or follow another, as `prefs`
/// say. Only Irori's start reads on the UI thread, for the reason [`follow`]'s
/// first read is; a switch in the settings reads in the background.
fn sync_wallpaper(prefs: &UiPrefs, first: bool, cx: &mut App) {
    let file = wallpaper_file(prefs);
    if cx
        .try_global::<WallpaperFollow>()
        .is_some_and(|f| f.file == file)
    {
        return;
    }
    // Dropping the old task stops its watch.
    if cx.has_global::<WallpaperFollow>() {
        cx.remove_global::<WallpaperFollow>();
    }
    let had = cx.has_global::<WallpaperTheme>();
    if had {
        cx.remove_global::<WallpaperTheme>();
    }
    let Some(path) = file.clone() else {
        cx.set_global(WallpaperFollow {
            file: None,
            _task: None,
        });
        if had {
            reapply(cx);
        }
        return;
    };
    let mut shown = None;
    if first {
        shown = wallpaper::read(&path).as_deref().and_then(wallpaper::parse);
        if let Some(themes) = shown.as_ref().and_then(wallpaper::Colors::themes) {
            set_wallpaper(themes, cx);
        }
    }
    let task = cx.spawn(async move |cx| {
        let load = |path: PathBuf| async move {
            wallpaper::read(&path).as_deref().and_then(wallpaper::parse)
        };
        if !first {
            let found = cx.background_executor().spawn(load(path.clone())).await;
            let themes = found.as_ref().and_then(wallpaper::Colors::themes);
            shown = found;
            cx.update(|cx| {
                if let Some(themes) = themes {
                    set_wallpaper(themes, cx);
                }
                if had || cx.has_global::<WallpaperTheme>() {
                    reapply(cx);
                }
            });
        }
        let Some((mut watch, mut changes)) = wallpaper::Watch::new(&path) else {
            return;
        };
        while changes.next().await.is_some() {
            cx.background_executor().timer(DESKTOP_SETTLE).await;
            while changes.try_recv().is_ok() {}
            watch.rewatch();
            let found = cx.background_executor().spawn(load(path.clone())).await;
            // A tool may remove the file before writing the next one; the
            // write wakes this up again. The same colours again need nothing.
            if found.is_none() || found == shown {
                continue;
            }
            let Some(themes) = found.as_ref().and_then(wallpaper::Colors::themes) else {
                tracing::warn!("the wallpaper's colours have no usable theme");
                continue;
            };
            shown = found;
            cx.update(|cx| {
                set_wallpaper(themes, cx);
                reapply(cx);
            });
        }
    });
    cx.set_global(WallpaperFollow {
        file,
        _task: Some(task),
    });
}

fn set_wallpaper(themes: DesktopThemes, cx: &mut App) {
    // Counted across files and switches, so another file's colours of the
    // same theme name are never taken for the ones applied.
    let revision = cx.try_global::<WallpaperRevision>().map_or(0, |r| r.0) + 1;
    cx.set_global(WallpaperRevision(revision));
    cx.set_global(WallpaperTheme(DesktopTheme {
        desktop: Desktop::Wallpaper,
        light: themes.light.map(Rc::new),
        dark: themes.dark.map(Rc::new),
        is_dark: themes.is_dark,
        frost: None,
        revision,
    }));
}

/// Apply the user's preferences again, after a theme they decide between
/// changed.
pub(crate) fn reapply(cx: &mut App) {
    let prefs = crate::backend(cx).settings.app().ui.clone();
    apply(&prefs, None, cx);
}

/// The bundled theme files, decompressed once for tests.
#[cfg(test)]
pub(crate) fn bundled() -> &'static [&'static str] {
    static TEST_THEMES: once_cell::sync::Lazy<Vec<&'static str>> =
        once_cell::sync::Lazy::new(|| {
            bundled_themes()
                .into_iter()
                .map(|s| &*Box::leak(s.into_boxed_str()))
                .collect()
        });
    TEST_THEMES.as_slice()
}

#[cfg(test)]
struct TestBundled;

#[cfg(test)]
impl IntoIterator for TestBundled {
    type Item = &'static str;
    type IntoIter = std::iter::Copied<std::slice::Iter<'static, &'static str>>;

    fn into_iter(self) -> Self::IntoIter {
        bundled().iter().copied()
    }
}

#[cfg(test)]
impl std::ops::Index<usize> for TestBundled {
    type Output = &'static str;

    fn index(&self, idx: usize) -> &Self::Output {
        &bundled()[idx]
    }
}

#[cfg(test)]
const BUNDLED: TestBundled = TestBundled;

/// Names and modes of the themes in one bundled file.
fn family_members(json: &str) -> FamilyEntry {
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(json) else {
        return FamilyEntry {
            name: SharedString::default(),
            members: Vec::new(),
        };
    };
    let name = doc["name"]
        .as_str()
        .map(|s| SharedString::from(s.to_string()))
        .unwrap_or_default();
    let members = doc["themes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let name = t["name"].as_str()?;
            Some((SharedString::from(name.to_string()), t["mode"] == "dark"))
        })
        .collect();
    FamilyEntry { name, members }
}

/// The sibling of `name` in the other colour mode: the last theme of that mode
/// in its family (the family's flagship, e.g. Catppuccin Mocha).
fn sibling(name: &str, dark: bool, cx: &App) -> Option<SharedString> {
    let families = cx.try_global::<Families>()?;
    families
        .0
        .iter()
        .find(|f| f.members.iter().any(|(n, _)| n.as_ref() == name))?
        .members
        .iter()
        .rev()
        .find(|(_, d)| *d == dark)
        .map(|(n, _)| n.clone())
}

fn parse_config_color(value: Option<&SharedString>, fallback: Hsla) -> Hsla {
    value
        .and_then(|s| gpui_kit::component::try_parse_color(s.as_ref()).ok())
        .unwrap_or(fallback)
}

fn variant_preview(
    family_name: &str,
    config: &ThemeConfig,
    name_override: Option<SharedString>,
    cx: &App,
) -> ThemeVariantPreview {
    let fallback = Theme::global(cx);
    let bg = parse_config_color(config.colors.background.as_ref(), fallback.background);
    let secondary = parse_config_color(config.colors.secondary.as_ref(), fallback.secondary);
    let primary = parse_config_color(config.colors.primary.as_ref(), fallback.primary);
    let border = parse_config_color(config.colors.border.as_ref(), fallback.border);
    let name = name_override.unwrap_or_else(|| config.name.clone());
    let short_label = name
        .as_ref()
        .strip_prefix(family_name)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| SharedString::from(s.to_string()))
        .unwrap_or_else(|| name.clone());
    ThemeVariantPreview {
        name,
        short_label,
        dark: config.mode.is_dark(),
        background: bg,
        secondary,
        primary,
        border,
    }
}

/// Bundled theme families with their real palette colors for the Appearance
/// theme gallery.
pub fn theme_families(cx: &App) -> Vec<ThemeFamilyPreview> {
    let Some(families) = cx.try_global::<Families>() else {
        return Vec::new();
    };
    let themes = ThemeRegistry::global(cx).themes();
    families
        .0
        .iter()
        .filter_map(|fam| {
            let variants: Vec<ThemeVariantPreview> = fam
                .members
                .iter()
                .filter_map(|(name, _)| {
                    themes
                        .get(name)
                        .map(|cfg| variant_preview(&fam.name, cfg, None, cx))
                })
                .collect();
            (!variants.is_empty()).then(|| ThemeFamilyPreview {
                name: fam.name.clone(),
                variants,
            })
        })
        .collect()
}

/// Palette swatch of the default theme (followed desktop, wallpaper, desktop
/// accent, or Irori Night/Day) for `dark`.
pub fn default_theme_swatch(dark: bool, cx: &App) -> ThemeVariantPreview {
    let fallback_name = if dark { DEFAULT_DARK } else { DEFAULT_LIGHT };
    let desktop_cfg = shown_desktop(cx).and_then(|d| {
        if dark {
            d.dark.as_ref().or(d.light.as_ref())
        } else {
            d.light.as_ref().or(d.dark.as_ref())
        }
    });
    let accent_cfg = cx.try_global::<DesktopAccent>().and_then(|a| {
        if dark {
            a.dark.as_ref()
        } else {
            a.light.as_ref()
        }
    });
    let cfg = desktop_cfg
        .cloned()
        .or_else(|| accent_cfg.cloned())
        .or_else(|| registered(fallback_name, cx));
    match cfg {
        Some(cfg) => variant_preview("", &cfg, Some(SharedString::default()), cx),
        None => {
            let theme = Theme::global(cx);
            ThemeVariantPreview {
                name: SharedString::default(),
                short_label: SharedString::default(),
                dark,
                background: theme.background,
                secondary: theme.secondary,
                primary: theme.primary,
                border: theme.border,
            }
        }
    }
}

/// Whether this host exposes a separate desktop accent color (not already
/// carried by a followed KDE/COSMIC/Omarchy desktop theme).
pub fn has_system_accent(cx: &App) -> bool {
    cx.try_global::<DesktopAccent>()
        .is_some_and(|a| a.light.is_some() || a.dark.is_some())
}

/// Names of the themes the user can pick, dark ones first. gpui-kit's own
/// unstyled defaults are left out: they are not Irori themes.
pub fn theme_names(cx: &App) -> Vec<(SharedString, bool)> {
    let mut names: Vec<(SharedString, bool)> = ThemeRegistry::global(cx)
        .sorted_themes()
        .into_iter()
        .filter(|t| !t.is_default)
        .map(|t| (t.name.clone(), t.mode.is_dark()))
        .collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    names
}

/// Whether the theme called `name` is a dark one, if it exists.
pub fn is_dark_theme(name: &str, cx: &App) -> Option<bool> {
    ThemeRegistry::global(cx)
        .themes()
        .get(&SharedString::from(name.to_string()))
        .map(|t| t.mode.is_dark())
}

/// The theme called `name`.
fn registered(name: &str, cx: &App) -> Option<Rc<ThemeConfig>> {
    ThemeRegistry::global(cx)
        .themes()
        .get(&SharedString::from(name.to_string()))
        .cloned()
}

/// The light and dark themes `prefs` call for.
fn pair(
    prefs: &UiPrefs,
    pack_pair: Option<&crate::pack_theme::ActivePackPair>,
    cx: &App,
) -> (Option<Rc<ThemeConfig>>, Option<Rc<ThemeConfig>>) {
    if let Some(theme) = high_contrast_theme(cx) {
        return (Some(theme.clone()), Some(theme));
    }
    let (light, dark) = if let Some(p) = pack_pair {
        (Some(p.light.clone()), Some(p.dark.clone()))
    } else {
        let find = |name: &str| registered(name, cx);
        let desktop = shown_desktop(cx).filter(|_| prefs.theme_name.is_empty());
        let accent = showing_accent(prefs, cx);
        let chosen = find(&prefs.theme_name);
        let for_mode = |dark: bool| {
            let fallback = if dark { DEFAULT_DARK } else { DEFAULT_LIGHT };
            if let Some(desktop) = desktop {
                let theme = if dark { &desktop.dark } else { &desktop.light };
                return theme.clone().or_else(|| find(fallback));
            }
            match &chosen {
                Some(t) if t.mode.is_dark() == dark => Some(t.clone()),
                Some(t) => sibling(&t.name, dark, cx)
                    .and_then(|n| find(&n))
                    .or_else(|| find(fallback)),
                None => accent
                    .and_then(|a| if dark { &a.dark } else { &a.light }.clone())
                    .or_else(|| find(fallback)),
            }
        };
        (for_mode(false), for_mode(true))
    };
    let (light, dark) = match prefs.accent_rgb() {
        Some(picked) => {
            let picked = gpui_kit::rgb(picked);
            let tint = |theme: Option<Rc<ThemeConfig>>| {
                let theme = theme?;
                Some(accented(&theme, picked).map(Rc::new).unwrap_or(theme))
            };
            (tint(light), tint(dark))
        }
        None => (light, dark),
    };
    // The user's appearance file has the last word unless safe mode suppresses add-ons.
    let suppressed = crate::state::try_backend(cx).is_some_and(|b| b.ext_host.is_suppressed());
    match (!suppressed)
        .then(|| cx.try_global::<appearance::Override>())
        .flatten()
    {
        Some(o) => {
            let over =
                |theme: Option<Rc<ThemeConfig>>| theme.map(|t| Rc::new(o.appearance.over(&t)));
            (over(light), over(dark))
        }
        None => (light, dark),
    }
}

/// Irori's themes in the system's accent, while they are the ones to show.
fn showing_accent<'a>(prefs: &UiPrefs, cx: &'a App) -> Option<&'a DesktopAccent> {
    cx.try_global::<DesktopAccent>().filter(|_| {
        prefs.theme_name.is_empty()
            && prefs.system_accent
            && prefs.accent_rgb().is_none()
            && !cx.has_global::<WallpaperTheme>()
    })
}

/// Apply theme, mode and base font size (application zoom) from preferences.
///
/// Cheap to call often: it does nothing when the result would not change, and
/// only rescales when just the interface size did.
pub fn apply(prefs: &UiPrefs, window: Option<&mut Window>, cx: &mut App) {
    let suppressed = crate::state::try_backend(cx).is_some_and(|b| b.ext_host.is_suppressed());
    let safe_prefs;
    let prefs = if suppressed {
        crate::pack_theme::clear_backdrop(cx);
        safe_prefs = UiPrefs {
            theme_name: String::new(),
            theme: ThemePreference::System,
            pack_slots: irori_core::settings::PackSlotsPrefs::default(),
            ..prefs.clone()
        };
        &safe_prefs
    } else {
        prefs
    };
    let system_dark = {
        let appearance = window
            .as_deref()
            .map(Window::appearance)
            .unwrap_or_else(|| cx.window_appearance());
        matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        )
    };
    let high_contrast = high_contrast_theme(cx);
    let pack_pair = if !suppressed && high_contrast.is_none() {
        crate::pack_theme::pair_for(
            prefs,
            registered(DEFAULT_LIGHT, cx),
            registered(DEFAULT_DARK, cx),
            system_dark,
            reduce_transparency(cx),
            cx,
        )
    } else {
        None
    };
    let is_dark = match prefs.theme {
        // The system's high-contrast theme comes in one mode.
        _ if high_contrast.is_some() => high_contrast.as_ref().is_some_and(|t| t.mode.is_dark()),
        ThemePreference::Dark => true,
        ThemePreference::Light => false,
        ThemePreference::System
            if let Some(d) = pack_pair.as_ref().and_then(|p| p.preferred_dark) =>
        {
            d
        }
        // The desktop's theme is what decides, and it can be set more quickly
        // than the portal reports the change.
        ThemePreference::System if prefs.theme_name.is_empty() && shown_desktop(cx).is_some() => {
            shown_desktop(cx).is_some_and(|d| d.is_dark)
        }
        ThemePreference::System => system_dark,
    };
    let font_size = prefs.font_size.clamp(12.0, 24.0);
    let layout = if suppressed || system_contrast(cx) {
        Default::default()
    } else {
        crate::pack_theme::active_layout(prefs, cx)
    };
    let surface = layout.surfaces;
    let desktop_size = (font_size * layout.typography.unwrap_or(1.)).clamp(12., 24.);
    let font_family = (!suppressed && high_contrast.is_none())
        .then(|| crate::pack_theme::fonts::family(prefs, false, cx))
        .flatten()
        .unwrap_or_else(|| font_family(prefs, cx));
    let (light, dark) = pair(prefs, pack_pair.as_ref(), cx);
    let name = |t: &Option<Rc<ThemeConfig>>| t.as_ref().map(|t| t.name.clone()).unwrap_or_default();
    let next = Applied {
        light: name(&light),
        dark: name(&dark),
        is_dark,
        font_size: font_size.to_bits(),
        desktop_size: desktop_size.to_bits(),
        panel: crate::surface::PanelStyle {
            panel: surface.panel,
            cover_edge: surface.cover_edge,
            border: surface.border,
            opacity: surface.opacity,
            tint: surface.tint,
            blur: surface.blur,
            opaque: prefs.translucency == irori_core::settings::Translucency::Off,
        },
        desktop: cx.try_global::<DesktopTheme>().map_or(0, |d| d.revision),
        wallpaper: cx
            .try_global::<WallpaperTheme>()
            .map_or(0, |w| w.0.revision),
        accent: showing_accent(prefs, cx).map_or(0, |a| a.revision),
        system: cx.try_global::<SystemLook>().map_or(0, |s| s.revision),
        // The system's high-contrast theme keeps its own colours.
        picked_accent: prefs
            .accent_rgb()
            .filter(|_| high_contrast_theme(cx).is_none()),
        font_family: font_family.clone(),
        appearance: if suppressed {
            0
        } else {
            cx.try_global::<appearance::Override>()
                .filter(|_| high_contrast_theme(cx).is_none())
                .map_or(0, |o| o.revision)
        },
        pack: if suppressed || pack_pair.is_none() {
            0
        } else {
            crate::pack_theme::active_pack_revision(cx)
        },
    };
    let previous = cx.try_global::<Applied>().cloned();
    if previous.as_ref() == Some(&next) {
        return;
    }
    let only_size = previous.is_some_and(|p| {
        Applied {
            font_size: next.font_size,
            desktop_size: next.desktop_size,
            ..p
        } == next
    });
    let zoomed = next.size(cx);
    let panel = next.panel_for(cx);
    cx.set_global(next);
    if only_size {
        Theme::update(cx, |theme| apply_font_size(theme, zoomed));
        return;
    }

    Theme::update(cx, |theme| {
        if let Some(l) = &light {
            theme.apply_config(l);
        }
        if let Some(d) = &dark {
            theme.apply_config(d);
        }
    });
    let mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);
    sync_scrollbar_mode(cx);
    // Changing mode reloads the theme file, including its typeface.
    // Restore the resolved choices after both colour configs are installed.
    Theme::update(cx, |theme| {
        apply_font_size(theme, zoomed);
        theme.font_family = font_family;
        theme.mono_font_family = MONO_FONT_FAMILY.into();
        hold_status_colors(theme);
    });
    panel.apply(cx);
    if cx
        .try_global::<SystemLook>()
        .is_some_and(|s| s.more_contrast)
    {
        Theme::update(cx, strengthen_borders);
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    lift_modal_dim(cx);
    let hud_colors = theme_hud_colors(Theme::global(cx));
    if let Some(backend) = crate::state::try_backend(cx)
        && backend.settings.app().hud.cached_theme_colors.as_ref() != Some(&hud_colors)
    {
        backend.settings.update_app(|a| {
            a.hud.cached_theme_colors = Some(hud_colors);
        });
    }
}

/// Map Windows' "Automatically hide scroll bars" accessibility setting to a
/// gpui-kit scrollbar mode. Windows enables auto-hide by default, expecting
/// scrollbars to reveal when the pointer hovers the right edge (not only while
/// scrolling); turning auto-hide off means scrollbars stay always visible.
#[cfg(any(target_os = "windows", test))]
fn windows_scrollbar_mode(auto_hide: bool) -> gpui_kit::component::scroll::ScrollbarMode {
    use gpui_kit::component::scroll::ScrollbarMode;
    if auto_hide {
        ScrollbarMode::Hover
    } else {
        ScrollbarMode::Always
    }
}

/// Keep gpui-kit's scrollbar mode aligned with Windows expectations so
/// scrollbars reveal on hover when Windows auto-hide is enabled and stay
/// visible when Windows "Always show scrollbars" is enabled.
fn sync_scrollbar_mode(cx: &mut App) {
    #[cfg(target_os = "windows")]
    {
        let mode = windows_scrollbar_mode(cx.should_auto_hide_scrollbars());
        if Theme::global(cx).scrollbar_mode != mode {
            Theme::set_scrollbar_mode(mode, cx);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cx;
}

/// Convert a GPUI [`Hsla`] color into 6 uppercase RGB hex digits (`RRGGBB`)
/// with no `#` prefix and no alpha suffix.
pub fn hsla_to_hex6(color: Hsla) -> String {
    let rgb = color.to_rgb();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("{:02X}{:02X}{:02X}", byte(rgb.r), byte(rgb.g), byte(rgb.b))
}

/// Extract a MangoHud-compatible 6-digit hex color palette from the active GPUI
/// [`Theme`].
pub fn theme_hud_colors(theme: &Theme) -> ThemeHudColors {
    ThemeHudColors {
        background_color: hsla_to_hex6(theme.background),
        text_color: hsla_to_hex6(theme.foreground),
        gpu_color: hsla_to_hex6(theme.chart_3),
        cpu_color: hsla_to_hex6(theme.chart_1),
        vram_color: hsla_to_hex6(theme.chart_5),
        ram_color: hsla_to_hex6(theme.info),
        engine_color: hsla_to_hex6(theme.chart_2),
        frametime_color: hsla_to_hex6(theme.success),
        io_color: hsla_to_hex6(theme.chart_4),
        battery_color: hsla_to_hex6(theme.warning),
        accent_color: hsla_to_hex6(theme.primary),
    }
}

/// The theme's dim behind dialogs and sheets, kept out of its reach.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
struct ModalDim(Hsla);

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl Global for ModalDim {}

/// gpui-kit paints this dim across the whole window surface, and on Linux that
/// includes the transparent margin client-side decorations keep for their
/// shadow, which shows as a dark band around the window. Clearing its colour
/// is the one hook that reaches every dialog and sheet, so [`modal_dim`] hands
/// the colour to the shell, which paints it inside the visible window.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn lift_modal_dim(cx: &mut App) {
    let dim = Theme::global(cx).overlay;
    if dim.a > 0. {
        cx.set_global(ModalDim(dim));
    }
    Theme::update(cx, |theme| theme.overlay = gpui_kit::transparent_black());
}

/// The dim the shell should paint over itself right now, if a dialog or sheet
/// is open and gpui-kit is not already painting it.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn modal_dim(window: &mut Window, cx: &mut App) -> Option<Hsla> {
    use gpui_kit::component::WindowExt as _;

    if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
        return None;
    }
    cx.try_global::<ModalDim>().map(|dim| dim.0)
}

/// gpui-kit paints the dim itself here: these windows have no shadow margin.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn modal_dim(_window: &mut Window, _cx: &mut App) -> Option<Hsla> {
    None
}

/// The theme's dim behind dialogs, for layers that dim the window
/// themselves (the guided tour), wherever gpui-kit's own dim went.
pub fn dim_colour(cx: &App) -> Hsla {
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if let Some(dim) = cx.try_global::<ModalDim>() {
        return dim.0;
    }
    Theme::global(cx).overlay
}

/// What status colours aim for, a little over WCAG's 4.5:1: alerts tint their
/// own background with the colour they write in.
const STATUS_CONTRAST: f32 = 4.8;
/// How much of its colour an alert mixes into its background.
const ALERT_TINT: f32 = 0.04;

/// Themes choose warning, danger, info and success by eye, and many light
/// ones read at 2:1 as text on their own page. Every alert and status line
/// writes in these colours, so hold them here instead of at each. A colour
/// that already reads stays exactly as the theme has it.
fn hold_status_colors(theme: &mut Theme) {
    let towards = if theme.mode.is_dark() {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    };
    let track_surfaces = [
        theme.background,
        theme.secondary,
        theme.popover,
        theme.switch_thumb,
    ];
    theme.switch = legible_towards(theme.switch, &track_surfaces, ICON_CONTRAST + 0.1, towards);
    let surfaces = [theme.background, theme.popover];
    let fix = |color: Hsla| {
        let tinted = surfaces.map(|s| tint(s, color));
        legible_towards(color, &tinted, STATUS_CONTRAST, towards)
    };
    // What sits on the colour when it fills a button or a badge.
    let on = |foreground: Hsla, fill: Hsla| {
        let best = if contrast(gpui_kit::white(), fill) > contrast(gpui_kit::black(), fill) {
            gpui_kit::white()
        } else {
            gpui_kit::black()
        };
        legible_towards(foreground, &[fill], TEXT_CONTRAST, best)
    };
    let t = &mut *theme;
    (t.warning, t.warning_hover, t.warning_active) =
        (fix(t.warning), fix(t.warning_hover), fix(t.warning_active));
    t.warning_foreground = on(t.warning_foreground, t.warning);
    (t.danger, t.danger_hover, t.danger_active) =
        (fix(t.danger), fix(t.danger_hover), fix(t.danger_active));
    t.danger_foreground = on(t.danger_foreground, t.danger);
    (t.info, t.info_hover, t.info_active) = (fix(t.info), fix(t.info_hover), fix(t.info_active));
    t.info_foreground = on(t.info_foreground, t.info);
    (t.success, t.success_hover, t.success_active) =
        (fix(t.success), fix(t.success_hover), fix(t.success_active));
    t.success_foreground = on(t.success_foreground, t.success);
}

/// Borders drawn to be seen, at the 3:1 WCAG asks of what marks a control, for
/// a user who asked the system for more contrast. Themes draw them faint on
/// purpose; a border that already reads stays as the theme has it.
fn strengthen_borders(theme: &mut Theme) {
    let towards = if theme.mode.is_dark() {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    };
    let surfaces = [
        theme.background,
        theme.secondary,
        theme.popover,
        theme.sidebar,
    ];
    let hold = |color: Hsla| legible_towards(color, &surfaces, ICON_CONTRAST + 0.1, towards);
    let t = &mut theme.colors;
    for border in [
        &mut t.border,
        &mut t.input,
        &mut t.sidebar_border,
        &mut t.title_bar_border,
        &mut t.status_bar_border,
        &mut t.window_border,
        &mut t.table_row_border,
    ] {
        *border = hold(*border);
    }
}

/// `color` at [`ALERT_TINT`] over `surface`, in sRGB.
fn tint(surface: Hsla, color: Hsla) -> Hsla {
    let (s, c) = (surface.to_rgb(), color.to_rgb());
    let mix = |a: f32, b: f32| a + (b - a) * ALERT_TINT;
    Rgba {
        r: mix(s.r, c.r),
        g: mix(s.g, c.g),
        b: mix(s.b, c.b),
        a: 1.0,
    }
    .into()
}

#[cfg(test)]
mod tests;
