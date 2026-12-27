//! Device-local collection artwork shared by both editors and the tab menu.
use super::{
    super::{collection_look::capsule_input, is_picture, pick_path},
    GamesEditor,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::Button,
    h_flex,
    input::InputState,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, Hsla, IntoElement, ObjectFit, ParentElement as _,
    Styled as _, StyledImage as _, WeakEntity, Window, div, linear_color_stop, linear_gradient,
    rems,
};
use irori_core::{GameId, GameInfo, Runner};
use irori_services::SmartCategory;
use irori_ui::{components::art_img_cover, i18n::t, models::LibraryModel, theme::UiColors};
use std::{path::Path, rc::Rc, sync::Arc};

const KEY: &str = "collectionBanner";

pub(crate) fn game_for_key(key: &str, lib: &LibraryModel) -> Option<Arc<GameInfo>> {
    let (runner, app) = key.split_once(':')?;
    lib.snapshot
        .get(&GameId::new(Runner::from_id(runner)?, app))
        .cloned()
}

fn landscape(game: &GameInfo) -> Option<&str> {
    [game.art_wide.as_deref(), game.art_background.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|s| !s.is_empty())
}

pub(crate) struct Banner {
    choice: Option<String>,
    members: Rc<Vec<Arc<GameInfo>>>,
    automatic: usize,
}

fn select<T: GamesEditor>(weak: &WeakEntity<T>, choice: Option<String>, cx: &mut App) {
    weak.update(cx, |editor, cx| {
        editor.pane_mut().banner.choice = choice;
        cx.notify()
    })
    .ok();
}
impl Banner {
    pub(crate) fn new(base: &SmartCategory) -> Self {
        Self {
            choice: base
                .extra
                .get(KEY)
                .and_then(|v| v.as_str())
                .map(str::to_owned),
            members: Rc::default(),
            automatic: 0,
        }
    }
    pub(crate) fn apply(&self, cat: &mut SmartCategory) {
        if let Some(choice) = &self.choice {
            cat.extra.insert(KEY.into(), choice.clone().into());
        } else {
            cat.extra.remove(KEY);
        }
    }
    pub(crate) fn refresh(
        &mut self,
        games: impl IntoIterator<Item = Arc<GameInfo>>,
        user: &irori_services::UserData,
    ) {
        let mut members: Vec<_> = games
            .into_iter()
            .filter(|g| landscape(g).is_some())
            .collect();
        members.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.id().cmp(&b.id())));
        self.automatic = members
            .iter()
            .enumerate()
            .rev()
            .max_by_key(|(_, game)| {
                user.playtime
                    .get(&game.id().key())
                    .and_then(|p| p.last_played.as_deref())
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            })
            .map_or(0, |(i, _)| i);
        self.members = Rc::new(members);
    }
    fn source(&self) -> Option<&str> {
        if let Some(choice) = self.choice.as_deref() {
            if choice == "none" {
                return None;
            }
            if let Some(file) = choice.strip_prefix("file:") {
                let path = Path::new(file);
                return (path.is_absolute() && is_picture(path)).then_some(file);
            }
            if let Some(key) = choice.strip_prefix("game:")
                && let Some(g) = self.members.iter().find(|g| g.id().key() == key)
            {
                return landscape(g);
            }
        }
        self.members.get(self.automatic).and_then(|g| landscape(g))
    }
    pub(crate) fn backdrop(&self, tint: Hsla, cx: &mut App) -> AnyElement {
        let c = UiColors::of(cx);
        let art = self
            .source()
            .and_then(|url| art_img_cover(url, 1000, 220, false, cx));
        div()
            .absolute()
            .inset_0()
            .bg(tint.opacity(0.26))
            .when_some(art, |el, img| {
                el.child(img.size_full().object_fit(ObjectFit::Cover))
            })
            .child(div().absolute().inset_0().bg(linear_gradient(
                90.,
                linear_color_stop(c.bg.opacity(0.95), 0.),
                linear_color_stop(c.bg.opacity(0.18), 1.),
            )))
            .into_any_element()
    }
    pub(crate) fn render<T: GamesEditor>(
        &self,
        name: &Entity<InputState>,
        lead: AnyElement,
        tint: Hsla,
        window: &Window,
        cx: &mut Context<T>,
    ) -> AnyElement {
        let weak = cx.entity().downgrade();
        let members = self.members.clone();
        let choice = self.choice.clone();
        let button = Button::new("collection-banner")
            .icon(IconName::Image)
            .rounded_full()
            .tooltip(t("library.sideload.preview.banner"))
            .dropdown_menu(move |menu, window, cx| {
                let auto = weak.clone();
                let none = weak.clone();
                let local = weak.clone();
                let pin = weak.clone();
                let mut menu = menu.item(
                    PopupMenuItem::new(t("library.look.panels_auto"))
                        .icon(IconName::Sparkles)
                        .checked(choice.is_none())
                        .on_click(move |_, _, cx| select(&auto, None, cx)),
                );
                let label = t("library.collection.games_heading");
                if members.is_empty() {
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .icon(IconName::Library)
                            .disabled(true),
                    );
                } else {
                    let games = members.clone();
                    let current = choice.clone();
                    menu = menu.submenu_with_icon(
                        Some(IconName::Library.into()),
                        label,
                        window,
                        cx,
                        move |sub, _, _| {
                            let mut sub = sub.scrollable(true);
                            for game in games.iter() {
                                let key = format!("game:{}", game.id().key());
                                let pin = pin.clone();
                                sub = sub.item(
                                    PopupMenuItem::new(game.title.clone())
                                        .checked(current.as_ref() == Some(&key))
                                        .on_click(move |_, _, cx| {
                                            select(&pin, Some(key.clone()), cx)
                                        }),
                                );
                            }
                            sub
                        },
                    );
                }
                menu.item(
                    PopupMenuItem::new(t("library.common.browse"))
                        .icon(IconName::FolderOpen)
                        .checked(choice.as_deref().is_some_and(|s| s.starts_with("file:")))
                        .on_click(move |_, _, cx| {
                            let fut = pick_path(false, t("library.common.browse"), cx);
                            let local = local.clone();
                            cx.spawn(async move |cx| {
                                if let Some(path) = fut.await
                                    && path.is_absolute()
                                    && is_picture(&path)
                                    && let Some(file) = path.to_str()
                                {
                                    cx.update(|cx| {
                                        select(&local, Some(format!("file:{file}")), cx)
                                    });
                                }
                            })
                            .detach();
                        }),
                )
                .item(
                    PopupMenuItem::new(t("library.metadata.none"))
                        .icon(IconName::Ban)
                        .checked(choice.as_deref() == Some("none"))
                        .on_click(move |_, _, cx| select(&none, Some("none".into()), cx)),
                )
            });
        h_flex()
            .relative()
            .w_full()
            .items_center()
            .gap_3()
            .rounded(rems(0.9))
            .overflow_hidden()
            .border_1()
            .border_color(tint.opacity(0.35))
            .px_3()
            .py_4()
            .child(self.backdrop(tint, cx))
            .child(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded_full()
                    .bg(UiColors::of(cx).bg)
                    .child(capsule_input(name, None, false, false, window, cx)),
            )
            .child(div().flex_none().w(gpui_kit::relative(0.23)))
            .child(button)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection_banner_follows_members_and_preserves_user_choice() {
        let mut cat = SmartCategory::default();
        let mut banner = Banner::new(&cat);
        let mut user = irori_services::UserData::default();
        let game = |id: &str| {
            Arc::new(GameInfo {
                runner: Some(Runner::Steam),
                app_name: id.into(),
                title: id.into(),
                art_wide: Some(format!("{id}.jpg")),
                ..Default::default()
            })
        };
        let a = game("1");
        let b = game("2");
        assert_eq!(banner.source(), None);
        banner.refresh([b.clone(), a.clone()], &user);
        assert_eq!(banner.source(), Some("1.jpg"));
        user.playtime.entry(b.id().key()).or_default().last_played =
            Some("2026-01-03T00:00:00Z".into());
        user.playtime.entry(a.id().key()).or_default().last_played =
            Some("2026-01-02T00:00:00Z".into());
        banner.refresh([a.clone(), b.clone()], &user);
        assert_eq!(banner.source(), Some("2.jpg"));
        banner.choice = Some(format!("game:{}", a.id().key()));
        banner.apply(&mut cat);
        let mut loaded = Banner::new(&cat);
        loaded.refresh([a, b.clone()], &user);
        assert_eq!(loaded.source(), Some("1.jpg"));
        loaded.refresh([b], &user);
        assert_eq!(loaded.source(), Some("2.jpg"));
        loaded.choice = Some("none".into());
        assert_eq!(loaded.source(), None);
        loaded.choice = Some("file:relative.jpg".into());
        assert_eq!(loaded.source(), None);
        loaded.choice = None;
        loaded.apply(&mut cat);
        assert!(!cat.extra.contains_key(KEY));
    }
}
