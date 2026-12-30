//! Small helpers shared by the management screens and extracted manage
//! satellites (`feature-downloads`, `feature-onboarding`, `feature-mods`,
//! `feature-discover`, `feature-emulators`, `feature-wine`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Size, WindowExt as _};
use gpui_kit::{
    AnyElement, AnyView, App, ElementId, IntoElement as _, Pixels, SharedString, Window,
};
use irori_services::Backend;

pub use crate::components::{
    CAPSULE_RADIUS, CapsuleBtn, CapsuleBtnVariant, GridSpec, cap_btn, cap_btn_xs, cap_icon_btn,
    capsule_input, capsule_select, card, card_grid, card_grid_capped, card_grid_columns,
    card_grid_natural_rows, divided_list, filter_toolbar_bar, heading_xs, muted_sm, muted_xs,
    responsive_grid, responsive_page_header, row_between, scrim_overlay, segmented_pill,
    segmented_track, status_banner_card, title_sm, tonal_pill_surface, tonal_secondary_btn,
    with_grid_arrows,
};
use crate::i18n::{t, t_args};
pub use crate::toast::{notify_error, notify_info, notify_success, notify_warning};

/// Pill/capsule border radius for buttons and chips across management screens.
pub const PILL: Pixels = CAPSULE_RADIUS;

/// Run a synchronous queue/settings mutation of the backend in strict FIFO
/// order on its blocking pool (they persist state files), never on the UI
/// thread.
pub fn backend_op(cx: &App, f: impl FnOnce(&Backend) + Send + 'static) {
    crate::state::enqueue_blocking(cx, f);
}

/// Navigate directly to the GitHub API token setting under Settings -> System -> Advanced.
pub fn open_github_token_settings(cx: &mut App) {
    crate::navigate(crate::Route::Settings("field:githubApiToken".into()), cx);
}

/// Warning banner for GitHub release-check rate limits with a 1-click shortcut
/// to add a personal GitHub API token in Settings.
pub fn github_rate_limit_banner(
    id: &'static str,
    title: Option<SharedString>,
    message: SharedString,
    cx: &App,
) -> AnyElement {
    let btn = cap_btn_xs(
        ElementId::Name(format!("{id}-add-token").into()),
        CapsuleBtnVariant::Outline,
        Some(IconName::KeyRound),
        t("manage.github.add_token"),
        |_, _, cx| open_github_token_settings(cx),
    )
    .into_any_element();
    status_banner_card(
        id,
        IconName::Clock,
        cx.theme().warning,
        title,
        message,
        Some(btn),
        cx,
    )
}

/// Render [`github_rate_limit_banner`] only when `limited_until` is still in
/// the future.
pub fn github_rate_limit_banner_for_reset(
    id: &'static str,
    limited_until: Option<u64>,
    title: Option<SharedString>,
    cx: &App,
) -> Option<AnyElement> {
    let now = irori_core::util::unix_now();
    let reset = limited_until.filter(|&r| r > now)?;
    let minutes = irori_core_io::github_releases::RateLimited { reset }.minutes_left(now);
    let message = t_args(
        "manage.wine.rate_limited",
        &[("minutes", &minutes.to_string())],
    );
    Some(github_rate_limit_banner(id, title, message, cx))
}

/// Wrapped plain-language tooltip built lazily on hover.
pub fn wrapped_tooltip(
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    crate::tooltip::plain(text, window, cx)
}

/// Medium dialog close button (`Primary` for Done, `Outline` for Cancel).
pub fn modal_close_btn(id: &'static str, label: SharedString, primary: bool) -> AnyElement {
    let variant = if primary {
        CapsuleBtnVariant::Primary
    } else {
        CapsuleBtnVariant::Outline
    };
    CapsuleBtn {
        size: Size::Medium,
        ..cap_btn(id, variant, None, label, |_, w, cx| w.close_dialog(cx))
    }
    .into_any_element()
}

/// Wrapped plain-language tooltip built lazily on hover.
pub fn plain_tooltip(text: SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    crate::tooltip::plain(text, window, cx)
}

/// Compact info icon button that shows `text` in a wrapped hover tooltip.
pub fn info_tip(id: impl Into<SharedString>, text: SharedString, cx: &App) -> AnyElement {
    crate::tooltip::info_tip(id, text, cx)
}

/// Format `path` with a leading `~/` when it sits under the user's home folder.
pub fn shorten_home_path(path: &std::path::Path) -> String {
    let home = irori_runtime::locations::home();
    if !home.as_os_str().is_empty()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}
