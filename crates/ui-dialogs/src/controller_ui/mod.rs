//! Shared controller UI primitives, connected-controller selector strip, and
//! overlay shortcut controls used by `feature-settings` (`overlay*`) and
//! `feature-controller`.

pub mod osk;
pub mod overlay_shortcuts;
pub mod strip;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Sizable as _, Size, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, Hsla, IntoElement as _, ParentElement as _,
    Pixels, SharedString, Styled as _, Window, div, rems, rgb,
};
use irori_settings_schema::controller_prefs::ControllerPrefs;

use irori_ui::backend;
use irori_ui::components::{CAPSULE_RADIUS, CapsuleBtn, CapsuleBtnVariant};
use irori_ui::gamepad::drawing::Shape;
use irori_ui::gamepad::{ControllerKind, PadButton};
use irori_ui::theme::UiColors;

pub use strip::{
    ControllerStripSpec, RefreshCallback, SelectedController, active_controller,
    active_controller_from, battery_text, connected_controllers, connection_icon, connection_label,
    kind_label, kind_text, render_connection_badge, render_controller_strip, select_controller,
    selected_controller_model,
};

/// Max content width for the Controller hub and Shortcuts pages.
pub const CONTROLLER_MAX_WIDTH_REM: f32 = 128.0;

static PROFILE_SYNC_GEN: AtomicU64 = AtomicU64::new(0);
static PROFILE_SYNC_LOCK: Mutex<()> = Mutex::new(());

/// Sync all controller profile JSON files to disk on the backend blocking pool,
/// coalescing rapid edits so only the latest generation writes.
pub fn sync_profile_files_async(prefs: ControllerPrefs, cx: &App) {
    let seq = PROFILE_SYNC_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let paths = irori_core::Paths::get().clone();
    drop(backend(cx).spawn_blocking_erased(Box::new(move || {
        let _g = PROFILE_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if PROFILE_SYNC_GEN.load(Ordering::SeqCst) == seq {
            prefs.sync_profile_files(&paths);
        }
    })));
}

/// Write a single controller profile JSON file on the backend blocking pool.
pub fn write_profile_file_async(
    prefs: ControllerPrefs,
    profile_id: String,
    path: PathBuf,
    context: &'static str,
    cx: &App,
) {
    drop(backend(cx).spawn_blocking_erased(Box::new(move || {
        let _g = PROFILE_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = prefs.write_profile_file(&profile_id, &path) {
            tracing::warn!(profile = %profile_id, path = %path.display(), error = %err, "{context}");
        }
    })));
}

pub fn guide_label(kind: ControllerKind) -> &'static str {
    match kind {
        ControllerKind::PlayStation4 | ControllerKind::PlayStation5 => "PS",
        ControllerKind::Nintendo => "Home",
        _ => "Guide",
    }
}

pub fn layout_family_name(kind: ControllerKind) -> &'static str {
    match Shape::of(kind) {
        Shape::PlayStation => "PlayStation",
        Shape::Nintendo => "Nintendo",
        Shape::Offset => "Xbox",
        Shape::SteamController => "Steam Controller",
    }
}

pub fn row() -> Div {
    h_flex().items_center()
}

pub fn wrap_row() -> Div {
    h_flex().flex_wrap().items_center()
}

pub fn row_between() -> Div {
    h_flex().w_full().min_w_0().items_center().justify_between()
}

pub fn txt_xs(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_xs().text_color(color).child(text.into())
}

pub fn dot(size_rem: f32, color: Hsla) -> Div {
    div()
        .size(rems(size_rem))
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
}

pub fn card_box(radius: Pixels, bg: Hsla, border: Hsla) -> Div {
    div().rounded(radius).bg(bg).border_1().border_color(border)
}

pub fn btn_ic(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    size: Size,
    icon: IconName,
    label: Option<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size,
        icon: Some(icon),
        label,
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), variant)
    }
}

pub fn capsule_dropdown(id: impl Into<ElementId>, size: Size) -> Button {
    Button::new(id)
        .outline()
        .with_size(size)
        .rounded(CAPSULE_RADIUS)
        .dropdown_caret(true)
}

pub fn menu_choice(
    label: impl Into<SharedString>,
    checked: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label.into())
        .checked(checked)
        .on_click(move |_, _, cx| on_click(cx))
}

fn face_button_accent(button: PadButton, shown: ControllerKind) -> Option<(Hsla, Hsla)> {
    let (dark, light): (Hsla, Hsla) = (rgb(0x0b1016).into(), rgb(0xf8fafc).into());
    let (hex, fg) = match (Shape::of(shown), button) {
        (Shape::Offset, PadButton::South) => (0x22c55e, dark),
        (Shape::Offset, PadButton::East) => (0xef4444, light),
        (Shape::Offset, PadButton::West) => (0x3b82f6, light),
        (Shape::Offset, PadButton::North) => (0xeab308, dark),
        (Shape::PlayStation, PadButton::South) => (0x60a5fa, dark),
        (Shape::PlayStation, PadButton::East) => (0xf87171, dark),
        (Shape::PlayStation, PadButton::West) => (0xe879f9, dark),
        (Shape::PlayStation, PadButton::North) => (0x34d399, dark),
        _ => return None,
    };
    Some((rgb(hex).into(), fg))
}

fn badge_shell(bg: Hsla, bd: Hsla, fg: Hsla, label: SharedString) -> Div {
    card_box(CAPSULE_RADIUS, bg, bd)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(fg)
        .child(label)
}

pub fn render_button_badge(button: PadButton, shown: ControllerKind, cx: &App) -> AnyElement {
    let label = shown.button_label(button);
    if matches!(
        button,
        PadButton::South | PadButton::East | PadButton::West | PadButton::North
    ) {
        let c = UiColors::of(cx);
        let (bg, fg, bd) = face_button_accent(button, shown)
            .map(|(bg, fg)| (bg, fg, bg))
            .unwrap_or((c.secondary, c.fg, c.border));
        return badge_shell(bg, bd, fg, label.into())
            .size_5()
            .font_bold()
            .into_any_element();
    }
    render_text_keycap(label, cx)
}

pub fn render_text_keycap(label: impl Into<SharedString>, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    badge_shell(c.muted_bg.opacity(0.85), c.border, c.fg, label.into())
        .h_5()
        .min_w(rems(1.45))
        .px_1p5()
        .font_semibold()
        .into_any_element()
}

pub fn controller_modes() -> Vec<(String, gpui_kit::SharedString)> {
    use irori_ui::i18n::t;
    let external = if cfg!(windows) {
        "PadForge"
    } else if cfg!(target_os = "macos") {
        "OpenJoystickDriver (beta)"
    } else {
        "InputPlumber"
    };
    vec![
        ("native".into(), "Irori".into()),
        ("auto".into(), t("settings.controller_map.automatic")),
        ("external".into(), external.into()),
        ("off".into(), t("settings.preview.off")),
    ]
}

/// Keep names and eligibility consistent across global and game settings.
pub fn layout_choices(
    prefs: &irori_settings_schema::controller_prefs::universal::Preferences,
    include_preview: bool,
) -> Vec<(String, SharedString)> {
    use irori_settings_schema::controller_prefs::universal::{DESK, Layout, SWAP};
    use irori_ui::i18n::t;
    let mut rows = vec![
        (SWAP.to_owned(), t("settings.controller_map.universal.swap")),
        (
            DESK.to_owned(),
            t("settings.controller_map.universal.keyboard"),
        ),
    ];
    rows.extend(prefs.profiles.iter().filter_map(|raw| {
        let layout = if include_preview {
            Layout::preview(raw)
        } else {
            Layout::decode(raw)
        }?;
        Some((layout.id, layout.name.into()))
    }));
    rows
}

/// The first item always inherits the matching global option. The native
/// fallback has a distinct off value that must survive upgrades.
pub fn controller_choices(prefs: &ControllerPrefs, path: &str) -> Vec<(String, SharedString)> {
    use irori_settings_schema::controller_prefs::{DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF};
    use irori_ui::i18n::{t, t_args};
    let universal = &prefs.universal;
    let (mut values, global) = match path {
        "iroriControllerBackend" => (
            controller_modes(),
            if universal.mode.is_empty() {
                "native"
            } else {
                universal.mode.as_str()
            },
        ),
        "iroriUniversalProfile" => (layout_choices(universal, false), universal.active.as_str()),
        _ => {
            let mut rows = vec![
                (
                    GAME_PROFILE_OFF.to_owned(),
                    t("settings.field.controller_profile.off"),
                ),
                (
                    DEFAULT_GAME_PROFILE_ID.to_owned(),
                    t("settings.controller_map.games.profile_default"),
                ),
            ];
            rows.extend(
                prefs
                    .game_profiles
                    .iter()
                    .map(|p| (p.id.clone(), p.name.clone().into())),
            );
            (rows, prefs.active_game_profile_id())
        }
    };
    let inherited = if path == "iroriControllerProfile" && !prefs.game_remap_enabled {
        t("settings.field.controller_profile.follow_global_off")
    } else {
        values
            .iter()
            .find(|(id, _)| id == global)
            .map(|(_, s)| {
                t_args(
                    "settings.field.controller_profile.follow_global_active",
                    &[("profile", s.as_ref())],
                )
            })
            .unwrap_or_else(|| t("settings.field.controller_profile.follow_global"))
    };
    values.insert(0, (String::new(), inherited));
    values
}
