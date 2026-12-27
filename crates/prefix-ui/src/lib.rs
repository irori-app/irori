//! Shared Wine and Proton component catalog and profile editor.
//! The host provides the settings language catalog and the chosen game.
pub mod prefix_profiles;
pub mod winetricks;

use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{AnyElement, App, IntoElement as _, ParentElement as _, Styled as _};

#[derive(Clone)]
pub enum ProfileTarget {
    Defaults,
    Game(irori_core::GameId),
}

/// Pill showing that a game setting is inherited from its managed Wine prefix.
pub fn prefix_provenance_badge(prefix_name: &str, cx: &App) -> AnyElement {
    irori_ui::settings_widgets::semantic_pill_tag(
        irori_ui::i18n::t_args("settings.field.from_prefix", &[("name", prefix_name)]),
        cx.theme().primary,
        cx,
    )
    .into_any_element()
}

/// Warning banner shown under a per-game Wine build picker when the prefix is
/// shared with other games.
pub fn with_shared_build_warning(
    picker: AnyElement,
    prefix_name: &str,
    other_games: &[String],
) -> AnyElement {
    let msg = irori_ui::i18n::t_args(
        "settings.wine.shared_build_warning",
        &[("prefix", prefix_name), ("games", &other_games.join(", "))],
    );
    v_flex()
        .w_full()
        .gap_2()
        .child(picker)
        .child(gpui_kit::component::alert::Alert::warning(
            "shared-prefix-build-warning",
            msg,
        ))
        .into_any_element()
}
