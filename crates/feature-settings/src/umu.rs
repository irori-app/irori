//! The umu panel of a game's Wine section: the umu database id the game
//! runs with when umu starts it, where that id came from, and a collapsible
//! search of the database to choose one (written as the game's `iroriUmuId`).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, Entity, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window, div,
};
use irori_core::GameId;
use irori_runtime::umu::{UmuEntry, UmuMatch, UmuSource};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, PillTone};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::user_actions::make_input;
use crate::widgets::{capsule_input_shell, muted};

const SUGGESTIONS: usize = 8;

pub(crate) struct UmuPanel {
    id: GameId,
    current: Option<Option<UmuMatch>>,
    query: Entity<InputState>,
    found: Option<Vec<UmuEntry>>,
    searching: bool,
    search_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl UmuPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = backend(cx)
            .game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_default();
        let query = make_input(title, t("settings.umu.search_placeholder"), window, cx);
        let settings = models(cx).settings.clone();
        let mut this = Self {
            _subscriptions: vec![
                cx.observe(&settings, |this, _, cx| this.refresh(cx)),
                cx.subscribe_in(&query, window, |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.search(cx);
                    }
                }),
            ],
            id,
            current: None,
            query,
            found: None,
            searching: false,
            search_open: false,
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::state::run_infallible(cx, async move { b.umu_id(&id).await });
        cx.spawn(async move |this, cx| {
            let current = task.await.flatten();
            let _ = this.update(cx, |this, cx| {
                this.current = Some(current);
                cx.notify();
            });
        })
        .detach();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.searching {
            return;
        }
        let query = self.query.read(cx).value().to_string();
        self.searching = true;
        self.found = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            b.umu_suggestions(&query, SUGGESTIONS).await
        });
        cx.spawn(async move |this, cx| {
            let found = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.searching = false;
                this.found = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(&mut self, umu_id: &str, cx: &mut Context<Self>) {
        backend(cx).settings.set_game_value(
            &self.id,
            "iroriUmuId",
            Some(serde_json::Value::String(umu_id.to_string())),
        );
        self.search_open = false;
        self.refresh(cx);
    }

    fn source_label(source: UmuSource) -> SharedString {
        match source {
            UmuSource::Setting => t("settings.umu.source.setting"),
            UmuSource::Store => t("settings.umu.source.store"),
            UmuSource::SteamApp => t("settings.umu.source.steam"),
            UmuSource::Title => t("settings.umu.source.title"),
        }
    }
}

impl Render for UmuPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let status_row = match &self.current {
            None => h_flex()
                .w_full()
                .items_center()
                .child(muted(t("settings.umu.looking"), cx)),
            Some(found) => {
                let leading = match found {
                    None => muted(t("settings.umu.none"), cx)
                        .min_w_0()
                        .truncate()
                        .into_any_element(),
                    Some(found) => h_flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(Pill::tonal(found.id.clone().into(), PillTone::Success))
                        .child(
                            muted(Self::source_label(found.source), cx)
                                .min_w_0()
                                .truncate()
                                .text_xs(),
                        )
                        .into_any_element(),
                };
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(leading)
                    .child(
                        CapsuleBtn::ghost("umu-toggle-search", t("settings.umu.search"))
                            .xs()
                            .btn_icon(if self.search_open {
                                IconName::ChevronUp
                            } else {
                                IconName::Search
                            })
                            .on_press(cx.listener(|this, _, _, cx| {
                                this.search_open = !this.search_open;
                                cx.notify();
                            })),
                    )
            }
        };

        let results = self.found.clone().map(|found| {
            if found.is_empty() {
                return v_flex().child(muted(t("settings.umu.no_results"), cx));
            }
            v_flex()
                .gap_1()
                .children(found.into_iter().enumerate().map(|(ix, entry)| {
                    let umu_id = entry.umu_id.clone();
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .child(format!("{} · {}", entry.title, entry.umu_id)),
                        )
                        .child(CapsuleBtn {
                            label: Some(t("settings.umu.use")),
                            ..CapsuleBtn::new(
                                ElementId::Name(format!("umu-use-{ix}").into()),
                                CapsuleBtnVariant::Outline,
                            )
                            .xs()
                            .on_press(cx.listener(move |this, _, _, cx| this.choose(&umu_id, cx)))
                        })
                }))
        });

        let search_body = self.search_open.then(|| {
            v_flex()
                .w_full()
                .pt_2p5()
                .mt_0p5()
                .border_t_1()
                .border_color(c.hairline)
                .gap_2p5()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            capsule_input_shell(cx)
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.query).appearance(false)),
                        )
                        .child(
                            CapsuleBtn::outline("umu-search", t("settings.umu.search"))
                                .btn_icon(IconName::Search)
                                .tip(t("settings.umu.hint"))
                                .busy(self.searching)
                                .on_press(cx.listener(|this, _, _, cx| this.search(cx))),
                        ),
                )
                .when_some(results, |p, r| p.child(r))
        });

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(status_row)
            .children(search_body)
    }
}
