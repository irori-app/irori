//! "Review duplicate added games": the added games that are probably one
//! game twice (`Backend::duplicate_games`: one added by hand and one
//! imported from another launcher, or a program added twice), each pair
//! with why.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_services::duplicates::{Duplicate, DuplicateReason};
use irori_ui::components::{CapsuleBtnVariant, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::{backend, models};

use super::{CapsuleBtnExt as _, muted_sm, muted_xs, open_modal, primary_btn};

pub fn open_duplicates_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| DuplicatesDialog::new(window, cx));
    open_modal(t("library.duplicates.title"), 40.0, dialog, window, cx);
}

struct DuplicatesDialog {
    pairs: Option<Vec<Duplicate>>,
    busy: Option<usize>,
}

impl DuplicatesDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = Self {
            pairs: None,
            busy: None,
        };
        this.load(window, cx);
        this
    }

    fn load(&self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            Ok(b.spawn_blocking(move || b2.duplicate_games()).await?)
        });
        cx.spawn_in(window, async move |this, cx| {
            let pairs = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                (this.pairs, this.busy) = (Some(pairs), None);
                cx.notify();
            });
        })
        .detach();
    }

    fn resolve(
        &mut self,
        index: usize,
        keep: Option<(GameId, GameId)>,
        pair: (GameId, GameId),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(index);
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            match keep {
                Some((keep, other)) => b.merge_duplicate(&keep, &other).await,
                None => {
                    let b2 = b.clone();
                    b.spawn_blocking(move || b2.keep_duplicates(&pair.0, &pair.1))
                        .await?
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = result {
                    this.busy = None;
                    irori_ui::toast::notify_error(t("library.duplicates.failed"), &e, window, cx);
                    cx.notify();
                } else {
                    this.load(window, cx);
                }
            });
        })
        .detach();
    }
}

fn reason_text(reason: DuplicateReason) -> SharedString {
    match reason {
        DuplicateReason::SameProgram => t("library.duplicates.reason.program"),
        DuplicateReason::SameFolder => t("library.duplicates.reason.folder"),
        DuplicateReason::SamePrefix => t("library.duplicates.reason.prefix"),
        DuplicateReason::SameTitle => t("library.duplicates.reason.title"),
    }
}

impl Render for DuplicatesDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(pairs) = &self.pairs else {
            return muted_sm(t("library.duplicates.looking"), cx).into_any_element();
        };
        if pairs.is_empty() {
            return muted_sm(t("library.duplicates.none"), cx).into_any_element();
        }
        let library = models(cx).library.read(cx).snapshot.clone();
        let title = |id: &GameId| -> String {
            library
                .get(id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string())
        };
        let busy = self.busy;
        let rows: Vec<_> = pairs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let (a, b) = (d.keep.clone(), d.other.clone());
                let (ta, tb, disabled) = (title(&a), title(&b), busy.is_some());
                let btn = |id: (&'static str, usize),
                           variant: CapsuleBtnVariant,
                           label: SharedString,
                           keep: Option<(GameId, GameId)>,
                           loading: bool| {
                    let pair = (a.clone(), b.clone());
                    primary_btn(
                        id,
                        label,
                        cx.listener(move |this, _, w, cx| {
                            this.resolve(i, keep.clone(), pair.clone(), w, cx)
                        }),
                    )
                    .with_variant(variant)
                    .with_disabled(disabled)
                    .with_loading(loading)
                };
                v_flex()
                    .id(ElementId::Name(format!("duplicate-{i}").into()))
                    .gap_2()
                    .py_2()
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().font_semibold().truncate().child(ta.clone()))
                            .child(div().truncate().child(tb.clone()))
                            .child(muted_xs(reason_text(d.reason), cx)),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .justify_end()
                            .child(btn(
                                ("duplicate-keep-both", i),
                                CapsuleBtnVariant::Ghost,
                                t("library.duplicates.keep_both"),
                                None,
                                false,
                            ))
                            .child(btn(
                                ("duplicate-keep-other", i),
                                CapsuleBtnVariant::Outline,
                                t_args("library.duplicates.keep", &[("title", &tb)]),
                                Some((b.clone(), a.clone())),
                                false,
                            ))
                            .child(btn(
                                ("duplicate-keep", i),
                                CapsuleBtnVariant::Primary,
                                t_args("library.duplicates.keep", &[("title", &ta)]),
                                Some((a.clone(), b.clone())),
                                busy == Some(i),
                            )),
                    )
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_2()
            .child(muted_sm(t("library.duplicates.description"), cx))
            .child(max_h_scroll(
                "duplicates-list",
                rems(28.),
                v_flex().child(divided_stack(rows, cx)),
            ))
            .into_any_element()
    }
}
