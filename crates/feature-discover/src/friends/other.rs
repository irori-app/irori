//! "Other sources": why the friends of other services aren't listed. Each
//! was checked: Discord's friends list needs a permission Discord grants
//! only to apps it approves, Epic Games keeps its friends service to its
//! own launcher, GOG publishes no friends API, and the other launchers keep
//! friends inside their own apps. Nothing is fetched here.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_ui::i18n::t;

use super::{FriendsDialog, FriendsSource};

/// Each source with its name, in display order. Names are brands and stay
/// as they are.
pub(super) const SOURCES: &[(&str, &str)] = &[
    ("discord", "Discord"),
    ("epic", "Epic Games"),
    ("gog", "GOG"),
    (
        "launchers",
        "Battle.net · EA app · Ubisoft Connect · Rockstar",
    ),
];

const LAUNCHERS_WITHOUT_BATTLENET: &str = "EA app · Ubisoft Connect · Rockstar";

/// Display name for the third-party launchers row: omits Battle.net when its
/// own opt-in Friends tab is shown.
pub(super) fn launchers_label(has_battlenet_tab: bool) -> &'static str {
    if has_battlenet_tab {
        LAUNCHERS_WITHOUT_BATTLENET
    } else {
        "Battle.net · EA app · Ubisoft Connect · Rockstar"
    }
}

/// Why `source`'s friends aren't listed.
pub(super) fn explanation(source: &str, has_battlenet_tab: bool) -> SharedString {
    match source {
        "discord" => t("manage.friends.other.discord"),
        "epic" => t("manage.friends.other.epic"),
        "gog" => t("manage.friends.other.gog"),
        _ if has_battlenet_tab => t("manage.friends.other.launchers"),
        _ => t("manage.friends.other.launchers_battlenet_opt_in"),
    }
}

impl FriendsDialog {
    pub(super) fn render_other_sources(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let has_battlenet = self.tabs.contains(&FriendsSource::BattleNet);
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("manage.friends.other.intro")),
            )
            .children(SOURCES.iter().map(|(id, name)| {
                let display_name = if *id == "launchers" {
                    launchers_label(has_battlenet)
                } else {
                    *name
                };
                h_flex()
                    .debug_selector(move || format!("friends-other-{id}"))
                    .gap_3()
                    .items_start()
                    .child(
                        Icon::new(IconName::Info)
                            .small()
                            .flex_shrink_0()
                            .text_color(muted),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().font_medium().child(display_name))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(explanation(id, has_battlenet)),
                            ),
                    )
            }))
            .into_any_element()
    }
}
