//! Paste a Nexus Mods Collection URL or `nxm://` deep link from `Stores > Mods`
//! and open the shared Collection preview modal.

use std::rc::Rc;

use crate::collection_modal::{CollectionModalStart, open_collection_modal};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_services_mods::parse_collection_url;
use irori_ui::components::{CAPSULE_RADIUS, ModalShellSpec, PillTone, open_modal_shell};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

pub(crate) fn open_import_collection_modal(game: GameId, window: &mut Window, cx: &mut App) {
    let modal = cx.new(|cx| ImportCollectionModal::new(game, window, cx));
    let mut spec = ModalShellSpec::new(t("manage.mod_store.collections.import_title"), 34.0);
    spec.icon = Some((IconName::Link, PillTone::Info));
    open_modal_shell(
        spec,
        Rc::new(move |_, _| modal.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

struct ImportCollectionModal {
    game: GameId,
    input: Entity<InputState>,
    error: Option<gpui_kit::SharedString>,
    _sub: Subscription,
}

impl ImportCollectionModal {
    fn new(game: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://www.nexusmods.com/games/…/collections/…")
        });
        let sub = cx.subscribe_in(&input, window, |this, _, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.submit(w, cx);
            } else if this.error.is_some() {
                this.error = None;
                cx.notify();
            }
        });
        Self {
            game,
            input,
            error: None,
            _sub: sub,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.input.read(cx).value().to_string();
        match parse_collection_url(&raw) {
            Some(col) => {
                let game = self.game.clone();
                window.close_dialog(cx);
                open_collection_modal(
                    game,
                    CollectionModalStart::Preview {
                        slug: col.slug,
                        revision: col.revision,
                    },
                    false,
                    window,
                    cx,
                );
            }
            None => {
                self.error = Some(t("manage.mod_store.collections.import_invalid"));
                cx.notify();
            }
        }
    }
}

impl Render for ImportCollectionModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        v_flex()
            .debug_selector(|| "col-import-root".into())
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("manage.mod_store.collections.import_hint")),
            )
            .child(Input::new(&self.input))
            .children(
                self.error
                    .clone()
                    .map(|err| div().text_xs().text_color(c.danger).child(err)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("col-import-cancel")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("manage.mod_store.cancel"))
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .child(
                        Button::new("col-import-open")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("manage.mod_store.collections.import_open"))
                            .on_click(cx.listener(|this, _, w, cx| this.submit(w, cx))),
                    ),
            )
    }
}
