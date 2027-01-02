//! Native controls only. Themes never receive account, friend or track data.
use super::*;
use data::Live;
use gpui_kit::{
    assets::IconName as I,
    component::{Icon, Sizable as _},
};
use irori_ui::hooks::manage::{FriendsSourceKind, open_friends_dialog};
use irori_ui::{
    ambient_media as audio, models,
    store_ports::{steam::FriendState, steam_port},
};

fn control(
    id: String,
    icon: I,
    title: SharedString,
    full: bool,
    cx: &App,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let wash = cx.theme().primary.opacity(0.18);
    h_flex()
        .id(id)
        .role(gpui_kit::Role::Button)
        .aria_label(title)
        .keyboard_focusable(cx)
        .size(rems(2.))
        .when(full, |d| d.w_full())
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .hover(move |s| s.bg(wash))
        .child(Icon::new(icon).small())
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            action(w, cx)
        })
        .into_any_element()
}

pub(super) fn music(
    p: &Part,
    index: usize,
    style: Option<ConsoleStyle>,
    width: f32,
    cx: &mut App,
) -> Option<AnyElement> {
    let external = models(cx)
        .now_playing
        .read(cx)
        .state
        .active_player()
        .cloned();
    let ambient = audio::try_controller(cx).and_then(|a| a.read(cx).now_playing_pill());
    let system = external
        .as_ref()
        .is_some_and(|e| e.playing || ambient.is_none());
    let compact = style.is_some_and(|s| s.compact_player);
    let small = compact && width < 18.;
    let mut info = v_flex().flex_1().min_w_0().gap_1();
    let art_size = rems(if compact { (width * 0.35).min(10.) } else { 3. });
    let mut line = h_flex().items_center().gap_2().min_w_0();
    let (playing, skip) = if let Some(e) = external.filter(|_| system) {
        if let Some(art) = irori_ui::models::now_playing_art_img(128, cx) {
            line = line.child(art.size(art_size).rounded_md().object_fit(ObjectFit::Cover));
        } else if compact {
            line = line.child(
                h_flex()
                    .justify_center()
                    .items_center()
                    .size(art_size)
                    .rounded_lg()
                    .bg(cx.theme().primary.opacity(0.13))
                    .child(Icon::new(I::Music).large()),
            );
        }
        info = info
            .child(
                div()
                    .truncate()
                    .text_sm()
                    .when(compact && !small, |d| d.text_lg())
                    .font_semibold()
                    .child(if e.title.is_empty() {
                        e.identity
                    } else {
                        e.title
                    }),
            )
            .when(!small, |d| {
                d.child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(e.artist),
                )
            });
        (e.playing, true)
    } else if let Some(a) = ambient {
        info = info.child(div().truncate().child(a.label));
        (!a.muted, a.can_skip)
    } else {
        return (!p.hide_empty).then(|| {
            h_flex()
                .gap_2()
                .child(Icon::new(I::Music))
                .child(caption(p))
                .child(t("addons.widgets.live.missing"))
                .into_any_element()
        });
    };
    let play = match (system, playing) {
        (true, true) => I::Pause,
        (true, false) => I::Play,
        (false, true) => I::VolumeX,
        (false, false) => I::Volume2,
    };
    let mut controls = h_flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(cx.theme().background.opacity(0.85));
    for (n, icon, label) in [
        (0, I::SkipBack, "addons.widgets.live.prev"),
        (
            1,
            play,
            if !system && !playing {
                "ui.trailer.unmute"
            } else if !system {
                "ui.trailer.mute"
            } else if playing {
                "addons.widgets.live.pause"
            } else {
                "addons.widgets.live.play"
            },
        ),
        (2, I::SkipForward, "addons.widgets.live.next"),
        (3, I::Minus, "addons.widgets.live.decrease"),
        (4, I::Plus, "addons.widgets.live.increase"),
    ] {
        if compact && n != 1 || !skip && matches!(n, 0 | 2) {
            continue;
        }
        controls = controls.child(control(
            format!("music-{index}-{n}"),
            icon,
            t(label),
            compact,
            cx,
            move |_, cx| {
                let delta = if n == 3 { -5 } else { 5 };
                if system {
                    let b = irori_ui::backend(cx);
                    irori_ui::run(cx, async move {
                        match n {
                            0 => b.hw.now_playing_previous().await,
                            1 => b.hw.now_playing_play_pause().await,
                            2 => b.hw.now_playing_next().await,
                            _ => b.hw.now_playing_step_volume(delta).await,
                        }
                    })
                    .detach();
                } else {
                    match n {
                        0 => audio::prev_track(cx),
                        1 => audio::toggle_mute(cx),
                        2 => audio::next_track(cx),
                        _ => {
                            audio::step_music_volume(delta, cx);
                        }
                    }
                }
            },
        ));
    }
    if compact {
        return Some(
            line.child(info.child(controls.when(!small, |d| d.mt_2()).shadow_md()))
                .into_any_element(),
        );
    }
    Some(
        v_flex()
            .min_w_0()
            .gap_1()
            .child(line.child(info))
            .child(controls)
            .into_any_element(),
    )
}

#[derive(Default)]
pub(super) struct Social {
    loading: Option<gpui_kit::Task<()>>,
    avatars: Vec<(String, String)>,
    count: Option<usize>,
}
fn refresh(state: &Entity<Live>, cx: &mut App) {
    let Some(port) = steam_port(cx).filter(|s| s.has_account()) else {
        return;
    };
    if state.read(cx).social.loading.is_some() {
        return;
    }
    let task = irori_ui::run(cx, async move { port.friends(false).await });
    state.update(cx, |s, cx| {
        s.social.loading = Some(cx.spawn(async move |weak, cx| {
            let result = task.await;
            weak.update(cx, |s, cx| {
                s.social = Social::default();
                if let Ok(Some(friends)) = result
                    && steam_port(cx).is_some_and(|s| s.has_account())
                {
                    let mut list = friends
                        .list
                        .into_iter()
                        .filter(|f| !matches!(f.state, FriendState::Offline))
                        .collect::<Vec<_>>();
                    s.social.count = Some(list.len());
                    list.sort_by_key(|f| f.playing.is_none());
                    s.social.avatars = list
                        .into_iter()
                        .take(4)
                        .map(|f| (f.name, f.avatar))
                        .collect();
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    });
}
pub(super) fn friends(
    p: &Part,
    i: usize,
    state: &Entity<Live>,
    cx: &mut App,
) -> Option<AnyElement> {
    friend_strip(p, i, state, false, cx)
}
pub(super) fn friend_strip(
    p: &Part,
    i: usize,
    state: &Entity<Live>,
    compact: bool,
    cx: &mut App,
) -> Option<AnyElement> {
    let available = steam_port(cx).is_some_and(|s| s.has_account());
    if p.hide_empty && !available {
        return None;
    }
    let live = &state.read(cx).social;
    let count = live.count;
    let avatars = live.avatars.clone();
    let loading = live.loading.is_some();
    let mut row = h_flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .child(div().truncate().text_sm().child(caption(p)));
    if available {
        for (pos, (name, url)) in avatars.into_iter().enumerate() {
            if let Some(pic) = irori_ui::components::art_img(&url, 64, true, cx) {
                row = row.child(
                    div()
                        .rounded_full()
                        .shadow_sm()
                        .when(compact && pos > 0, |d| d.ml(rems(-0.7)))
                        .child(
                            pic.size(rems(1.8))
                                .rounded_full()
                                .object_fit(ObjectFit::Cover),
                        ),
                );
            } else {
                row = row.child(
                    div()
                        .text_sm()
                        .child(name.chars().take(1).collect::<String>()),
                );
            }
        }
        if let Some(n) = count {
            row = row.child(if compact {
                format!("+{n}")
            } else {
                n.to_string()
            });
        }
        let owner = state.clone();
        row = row.child(control(
            format!("friends-refresh-{i}"),
            if loading { I::Clock } else { I::RefreshCw },
            t("addons.widgets.live.refresh"),
            false,
            cx,
            move |_, cx| refresh(&owner, cx),
        ));
    }
    let source = if available {
        FriendsSourceKind::Steam
    } else if irori_ui::store_ports::launchers_port(cx).is_some_and(|p| p.has_xbox_account()) {
        FriendsSourceKind::Xbox
    } else if irori_ui::store_ports::battlenet_port(cx).is_some_and(|p| p.friends_enabled()) {
        FriendsSourceKind::BattleNet
    } else {
        if compact {
            return Some(row.child(Icon::new(I::Users)).into_any_element());
        }
        return Some(
            v_flex()
                .gap_1()
                .items_center()
                .child(row)
                .child(
                    div()
                        .text_center()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("addons.widgets.live.signed_out")),
                )
                .into_any_element(),
        );
    };
    Some(
        row.child(control(
            format!("friends-open-{i}"),
            I::Users,
            t("addons.widgets.live.title"),
            false,
            cx,
            move |w, cx| open_friends_dialog(source, w, cx),
        ))
        .into_any_element(),
    )
}
