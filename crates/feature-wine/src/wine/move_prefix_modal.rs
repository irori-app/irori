//! Modal for moving an existing game into another managed/discovered prefix
//! (or resetting it to its default prefix), with explicit notice that saves and
//! registry entries in the previous prefix stay behind.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_services_prefixes::PrefixServiceExt as _;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{notify_error, notify_success};

#[derive(Debug, Clone, PartialEq, Eq)]
struct PrefixTargetItem {
    /// Empty string = reset to game's default prefix.
    value: SharedString,
    title: SharedString,
}

impl SelectItem for PrefixTargetItem {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

/// Open the "Move to prefix..." dialog for `id`.
pub fn open_move_to_prefix_modal(id: GameId, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| MovePrefixModal::new(id, window, cx));
    irori_ui::components::open_dialog(window, cx, move |dialog, _, _| {
        dialog
            .title(t("manage.wine.prefixes.move.title"))
            .width(gpui_kit::px(480.))
            .child(view.clone())
    });
}

struct MovePrefixModal {
    focus: FocusHandle,
    game_id: GameId,
    game_title: String,
    select: Entity<SelectState<Vec<PrefixTargetItem>>>,
    selected_path: Option<PathBuf>,
    loading: bool,
    _sub: Subscription,
}

impl Focusable for MovePrefixModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MovePrefixModal {
    fn new(game_id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let b = backend(cx);
        let game_title = b
            .game(&game_id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| game_id.app_name.to_string());
        let select =
            cx.new(|cx| SelectState::new(Vec::<PrefixTargetItem>::new(), None, window, cx));
        let sub = cx.subscribe_in(
            &select,
            window,
            |this, _, e: &SelectEvent<Vec<PrefixTargetItem>>, _, cx| {
                let SelectEvent::Confirm(val) = e;
                this.selected_path = val
                    .as_ref()
                    .filter(|v| !v.is_empty())
                    .map(|v| PathBuf::from(v.as_ref()));
                cx.notify();
            },
        );
        let mut this = Self {
            focus,
            game_id,
            game_title,
            select,
            selected_path: None,
            loading: true,
            _sub: sub,
        };
        this.load_targets(window, cx);
        this
    }

    fn load_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let current = b
            .game_prefix_provenance(&self.game_id)
            .map(|p| p.prefix_path);
        let task = irori_ui::run(cx, async move { Ok(b.list_all_prefixes().await) });
        cx.spawn_in(window, async move |this, cx| {
            let prefixes = task.await.unwrap_or_default();
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                let mut items = vec![PrefixTargetItem {
                    value: SharedString::default(),
                    title: t("manage.wine.prefixes.move.default_option"),
                }];
                let mut selected_ix = 0usize;
                for p in prefixes {
                    if p.is_launcher {
                        continue;
                    }
                    let path_str = p.path.display().to_string();
                    let label = if p.is_managed {
                        format!("{} ({path_str})", p.name)
                    } else {
                        path_str.clone()
                    };
                    if current.as_deref() == Some(p.path.as_path()) {
                        selected_ix = items.len();
                        this.selected_path = Some(p.path.clone());
                    }
                    items.push(PrefixTargetItem {
                        value: path_str.into(),
                        title: label.into(),
                    });
                }
                this.select.update(cx, |sel, cx| {
                    sel.set_items(items, window, cx);
                    sel.set_selected_index(Some(IndexPath::default().row(selected_ix)), window, cx);
                });
                this.loading = false;
                cx.notify();
            }) {
                tracing::debug!("move prefix modal closed before targets loaded: {e:#}");
            }
        })
        .detach();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        match b.move_game_to_prefix(&self.game_id, self.selected_path.clone()) {
            Ok(()) => {
                window.close_dialog(cx);
                notify_success(
                    t_args(
                        "manage.wine.prefixes.move.done",
                        &[("game", &self.game_title)],
                    ),
                    window,
                    cx,
                );
            }
            Err(e) => notify_error(t("manage.wine.prefixes.move.failed"), &e, window, cx),
        }
    }
}

impl Render for MovePrefixModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        v_flex()
            .id("move-prefix-modal")
            .track_focus(&self.focus)
            .w_full()
            .gap_3()
            .child(div().text_sm().text_color(c.muted).child(t_args(
                "manage.wine.prefixes.move.subtitle",
                &[("game", &self.game_title)],
            )))
            .child(if self.loading {
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_sm()
                    .text_color(c.muted)
                    .child(Spinner::new().small())
                    .child(t("manage.wine.prefixes.loading"))
                    .into_any_element()
            } else {
                Select::new(&self.select).into_any_element()
            })
            .child(Alert::warning(
                "move-prefix-saves-notice",
                t("manage.wine.prefixes.move.saves_notice"),
            ))
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("move-prefix-cancel")
                            .ghost()
                            .rounded_full()
                            .label(t("manage.wine.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("move-prefix-apply")
                            .primary()
                            .rounded_full()
                            .icon(IconName::FolderInput)
                            .disabled(self.loading)
                            .label(t("manage.wine.prefixes.move.cta"))
                            .on_click(cx.listener(|this, _, w, cx| this.apply(w, cx))),
                    ),
            )
    }
}
