//! Steam friends currently playing the game on an open desktop or Big Screen page.
//! A page keeps a bounded preview, never the entire roster or any chat data.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription, Task, div,
    rems,
};
use irori_services::SteamLink;

use irori_ui::hooks::{FriendsSourceKind, friends_hub_available, open_friends_dialog};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::{
    steam::{FRIENDS_MAX_AGE, Friends},
    steam_port,
};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible};

type Owner = (u64, u64);

/// Only a store's own identifier or an explicit user link can bind a presence
/// to this page. A title or scraped metadata might point to another edition.
fn app_for(link: SteamLink) -> Option<u32> {
    match link {
        SteamLink::Own(app) | SteamLink::Chosen(app) if app != 0 => Some(app),
        _ => None,
    }
}

fn current_owner(cx: &App) -> Option<Owner> {
    if !friends_hub_available(cx)
        || !cx
            .try_global::<irori_ui::Models>()?
            .accounts
            .read(cx)
            .online
        || irori_ui::models::working_offline(cx)
    {
        return None;
    }
    steam_port(cx)?.friends_identity()
}

fn valid_for(owner: Owner, current: Option<Owner>, read_at: Instant) -> bool {
    current == Some(owner) && read_at.elapsed() < FRIENDS_MAX_AGE
}

struct Preview {
    count: usize,
    names: String,
    read_at: Instant,
}

impl Preview {
    fn from_snapshot(friends: &Friends, app: u32) -> Option<Self> {
        if !friends.is_fresh() {
            return None;
        }
        let mut names = Vec::with_capacity(3);
        let mut count = 0;
        for friend in friends.playing(app) {
            count += 1;
            let name = friend.name.trim();
            if names.len() < 3 && !name.is_empty() {
                names.push(name);
            }
        }
        if count == 0 {
            return None;
        }
        Some(Self {
            count,
            names: names.join(", "),
            read_at: friends.read_at?,
        })
    }

    fn remaining(&self) -> Duration {
        FRIENDS_MAX_AGE.saturating_sub(self.read_at.elapsed())
    }
}

/// Drop the handle when the page closes, including when switching games.
struct GameFriends(Entity<Presence>);

pub fn watch_game_friends(
    link: SteamLink,
    page: gpui_kit::EntityId,
    cx: &mut App,
) -> Option<irori_ui::hooks::manage::GameFriends> {
    let app = app_for(link)?;
    if !friends_hub_available(cx) || steam_port(cx).is_none() {
        return None;
    }
    let models = cx.try_global::<irori_ui::Models>()?.clone();
    let state = cx.new(|cx: &mut Context<Presence>| {
        let mut presence = Presence {
            app,
            page,
            owner: None,
            preview: None,
            request: None,
            _subscriptions: [
                cx.observe(&models.accounts, |this, _, cx| this.sync(cx)),
                cx.observe(&models.settings, |this, _, cx| this.sync(cx)),
            ],
        };
        presence.sync(cx);
        presence
    });
    Some(Box::new(GameFriends(state)))
}

impl irori_ui::hooks::manage::GameFriendView for GameFriends {
    /// For the controller action. An expired snapshot is never actionable.
    fn app_id(&self, cx: &App) -> Option<u32> {
        let state = self.0.read(cx);
        state.visible(cx).map(|_| state.app)
    }

    fn open(&self, window: &mut gpui_kit::Window, cx: &mut App) {
        if let Some(app) = self.app_id(cx) {
            open_friends_dialog(FriendsSourceKind::SteamGame(app), window, cx);
        }
    }

    /// Keep the focus ring around the action instead of the entire overview row.
    fn view(&self, focus: Option<gpui_kit::Hsla>, cx: &App) -> Option<AnyElement> {
        let state = self.0.read(cx);
        let preview = state.visible(cx)?;
        let chip = presence_chip(state.app, preview, state.owner?, cx);
        let row = h_flex().min_w_0();
        Some(match focus {
            Some(color) => row
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .rounded_full()
                        .border_2()
                        .border_color(color)
                        .child(chip),
                )
                .into_any_element(),
            None => row.child(chip).into_any_element(),
        })
    }
}

struct Presence {
    page: gpui_kit::EntityId,
    app: u32,
    owner: Option<Owner>,
    preview: Option<Preview>,
    request: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Presence {
    fn visible(&self, cx: &App) -> Option<&Preview> {
        let preview = self.preview.as_ref()?;
        valid_for(self.owner?, current_owner(cx), preview.read_at).then_some(preview)
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let owner = current_owner(cx);
        if self.owner == owner {
            return;
        }
        self.request = None;
        self.preview = None;
        self.owner = owner;
        App::notify(cx, self.page);
        let (Some(owner), Some(port)) = (owner, steam_port(cx)) else {
            return;
        };
        let app = self.app;
        // friends(false) shares the account-scoped cache with the hub. Only
        // refresh a visible positive result. Stop on no match, failure, any
        // account transition or when the page and its task are dropped.
        self.request = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(task)) = this.update(cx, |state, cx| {
                    if state.owner != Some(owner) {
                        return None;
                    }
                    // Hide the expired result even while the next read is in flight.
                    if state.preview.take().is_some() {
                        App::notify(cx, state.page);
                    }
                    if current_owner(cx) != Some(owner) {
                        return None;
                    }
                    let port = port.clone();
                    Some(
                        irori_ui::run(cx, async move {
                            if port.friends_identity() != Some(owner) {
                                return Ok(None);
                            }
                            let Some(snapshot) = port.friends(false).await? else {
                                return Ok(None);
                            };
                            Ok(Preview::from_snapshot(&snapshot, app))
                        })
                        .abort_on_drop(),
                    )
                }) else {
                    return;
                };
                let preview = task.await.ok().flatten();
                let Ok(Some(delay)) = this.update(cx, |state, cx| {
                    if state.owner != Some(owner) || current_owner(cx) != Some(owner) {
                        return None;
                    }
                    state.preview = preview;
                    App::notify(cx, state.page);
                    state.preview.as_ref().map(Preview::remaining)
                }) else {
                    return;
                };
                cx.background_executor().timer(delay).await;
            }
        }));
    }
}

fn presence_chip(app: u32, preview: &Preview, owner: Owner, cx: &App) -> AnyElement {
    let label = t_args(
        "ui.game_friends.playing",
        &[("count", &preview.count.to_string())],
    );
    let tip = t("ui.game_friends.open");
    let bg = cx.theme().secondary;
    let success = legible(cx.theme().success, &[bg], ICON_CONTRAST, cx);
    let hover = bg.blend(cx.theme().foreground.opacity(0.06));
    let read_at = preview.read_at;
    h_flex()
        .id("game-friends")
        .debug_selector(|| "game-friends".into())
        .keyboard_focusable(cx)
        .aria_label(format!("{tip} · {label} · {}", preview.names))
        .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
        .cursor_pointer()
        .min_w_0()
        .max_w_full()
        .h(rems(2.15))
        .gap_2()
        .px_3()
        .items_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .hover(move |d| d.bg(hover))
        .text_sm()
        .text_color(cx.theme().foreground)
        .child(
            Icon::new(IconName::Users)
                .small()
                .flex_shrink_0()
                .text_color(success),
        )
        .child(div().min_w_0().truncate().font_semibold().child(label))
        .child(
            div()
                .min_w_0()
                .max_w(rems(21.))
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(preview.names.clone()),
        )
        .child(Icon::new(IconName::ChevronRight).small().flex_shrink_0())
        .on_click(move |_, window, cx| {
            if valid_for(owner, current_owner(cx), read_at) {
                open_friends_dialog(FriendsSourceKind::SteamGame(app), window, cx);
            }
        })
        .into_any_element()
}

#[cfg(test)]
mod tests;
