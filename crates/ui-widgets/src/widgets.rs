//! Bounded native desktop dashboard and shelf renderer.
use crate::host::GameInfo;
use crate::host::settings::widgets::*;
use crate::host::{
    hooks::addons,
    i18n::t,
    nav::{Route, navigate},
    style::KeyboardFocusable as _,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Render, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex},
    div, img,
    prelude::FluentBuilder as _,
    rems,
};
use std::sync::Arc;
mod data;
pub mod grid;
pub mod images;
pub mod library;
mod live_tools;
pub mod media;
pub mod panel;
pub mod shelf;
pub use panel::render;
pub use shelf::library_shelf;
pub trait Labels {
    fn name(self) -> SharedString;
    fn games(self) -> bool;
    fn icon(self) -> gpui_kit::assets::IconName;
}
impl Labels for Source {
    fn games(self) -> bool {
        !matches!(
            self,
            Self::Text
                | Self::News
                | Self::Clock
                | Self::Downloads
                | Self::Activity
                | Self::Selection
                | Self::Music
                | Self::Friends
                | Self::Media
                | Self::Decor
        )
    }
    fn name(self) -> SharedString {
        use Source::*;
        t(match self {
            Resume => "library.top.continue_playing",
            Pin => "shell.nav.pinned",
            Random => "library.random.title",
            Shelf => "library.smart.rule.category",
            Count => "library.collection.games_heading",
            Playtime => "game.info.playtime",
            Activity => "addons.widgets.activity",
            Achievements => "game.header.achievements",
            Retro => "addons.label.retroachievements",
            Downloads => "shell.nav.downloads",
            News => "game.info.tab_news",
            Text => "addons.studio.text",
            Picture => "addons.widgets.art",
            Clock => "addons.widgets.clock",
            Extension => "settings.addons.extensions",
            Selection => "ui.studio.spotlight",
            Rediscover => "addons.widgets.return",
            Latest => "addons.widgets.latest",
            Media => "addons.widgets.media",
            Decor => "addons.widgets.decor",
            Slideshow => "addons.widgets.slides",
            Music => "addons.widgets.live.scope_label",
            Friends => "addons.widgets.live.title",
        })
    }
    fn icon(self) -> gpui_kit::assets::IconName {
        use Source::*;
        use gpui_kit::assets::IconName as I;
        match self {
            Resume => I::CirclePlay,
            Pin => I::Pin,
            Random => I::Dices,
            Shelf => I::LibraryBig,
            Count => I::Gamepad2,
            Playtime => I::Timer,
            Activity => I::ChartColumn,
            Achievements => I::Trophy,
            Retro => I::Medal,
            Downloads => I::Download,
            News => I::Newspaper,
            Text => I::FileText,
            Picture => I::Image,
            Clock => I::Clock,
            Extension => I::Puzzle,
            Selection => I::Gamepad2,
            Rediscover => I::Calendar,
            Latest => I::Trophy,
            Media => I::Image,
            Decor => I::Palette,
            Slideshow => I::Images,
            Music => I::Music,
            Friends => I::Users,
        }
    }
}
pub fn caption(p: &Part) -> SharedString {
    if p.title.trim().is_empty() {
        p.source.name()
    } else {
        p.title.clone().into()
    }
}
pub fn art(i: usize) -> gpui_kit::Img {
    img(crate::host::pack_theme::studio_art::sample(i % 3).image(true))
        .size_full()
        .object_fit(ObjectFit::Cover)
}
fn finish(tile: &Tile, cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .p_2()
        .gap_1()
        .min_w_0()
        .overflow_hidden()
        .rounded_lg()
        .border_1()
        .border_color(if tile.finish == Finish::Outline {
            theme.primary
        } else {
            theme.border
        })
        .bg(if tile.finish == Finish::Accent {
            theme.primary.opacity(0.13)
        } else {
            theme.secondary
        })
}

fn widget_time() -> String {
    chrono::Local::now().format("%H:%M").to_string()
}
fn activity_day(started: &str) -> Option<usize> {
    let date = chrono::DateTime::parse_from_rfc3339(started)
        .ok()?
        .with_timezone(&chrono::Local)
        .date_naive();
    let day = (chrono::Local::now().date_naive() - date).num_days();
    (0..28).contains(&day).then_some(day as usize)
}
