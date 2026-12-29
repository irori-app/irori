//! The installed Nexus Mods collections above the game's mod list.

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Window, div,
};
use irori_services_mods::ModsServiceExt as _;
use irori_ui::backend;
use irori_ui::components::Pill;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::{ModsPanel, muted_xs};
use crate::collection_manage::{activity_mark, collection_buttons};

impl ModsPanel {
    pub(super) fn load_collections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        load(self.id.clone(), window, cx, |this: &mut Self, found| {
            this.collections = found;
        });
    }

    pub(super) fn render_installed_collections(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        collection_card(&self.id, &self.collections, cx)
    }
}

use gpui_kit::{AnyView, App, AppContext as _, Render};
use irori_core::GameId;
use irori_services_mods::InstalledCollectionSummary;

struct Summary {
    id: GameId,
    items: Vec<InstalledCollectionSummary>,
}

pub(crate) fn summary(id: GameId, w: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        load(id.clone(), w, cx, |this: &mut Summary, items| {
            this.items = items;
        });
        Summary {
            id,
            items: Vec::new(),
        }
    })
    .into()
}

/// Read the game's collections, then ask which have an update: the first
/// answer needs no network, so it shows at once.
fn load<V: 'static>(
    game: GameId,
    window: &mut Window,
    cx: &mut Context<V>,
    apply: fn(&mut V, Vec<InstalledCollectionSummary>),
) {
    let b = backend(cx);
    let (local, id) = (b.clone(), game.clone());
    let first = irori_ui::run(cx, async move { local.installed_collections(&id).await });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(found) = first
            .await
            .inspect_err(|e| tracing::warn!("reading the installed collections: {e:#}"))
        else {
            return;
        };
        let any = !found.is_empty();
        let shown = this.update(cx, |this, cx| {
            apply(this, found);
            cx.notify();
        });
        if shown.is_err() || !any {
            return;
        }
        let Ok(second) = cx.update(|_, cx| {
            irori_ui::run(
                cx,
                async move { b.installed_collections_checked(&game).await },
            )
        }) else {
            return;
        };
        match second.await {
            Ok(found) => {
                let marked = this.update(cx, |this, cx| {
                    apply(this, found);
                    cx.notify();
                });
                if let Err(e) = marked {
                    tracing::debug!(?e, "view closed before the update check ended");
                }
            }
            Err(e) => tracing::warn!("checking the collections for updates: {e:#}"),
        }
    })
    .detach();
}

impl Render for Summary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        collection_card(&self.id, &self.items, cx)
            .unwrap_or_else(|| gpui_kit::Empty.into_any_element())
    }
}

fn collection_card(
    id: &GameId,
    items: &[InstalledCollectionSummary],
    cx: &App,
) -> Option<AnyElement> {
    if items.is_empty() {
        return None;
    }
    let rows = items.iter().enumerate().map(|(ix, found)| {
        let (mark, tone) = activity_mark(found);
        let count = found.mods.to_string();
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(UiColors::of(cx).secondary.opacity(0.5))
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(gpui_kit::rems(9.))
                    .child(
                        div()
                            .line_clamp(2)
                            .overflow_hidden()
                            .text_sm()
                            .font_medium()
                            .child(found.name.clone()),
                    )
                    .child(muted_xs(
                        t_args("game.mods.coll_installed_mods", &[("count", &count)]),
                        cx,
                    )),
            )
            .child(Pill::tonal(mark, tone))
            .children(collection_buttons(id, found, ix))
    });
    let card = surface_box(cx)
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .px_2()
                .child(
                    gpui_kit::component::Icon::new(IconName::Package)
                        .text_color(UiColors::of(cx).primary),
                )
                .text_sm()
                .font_semibold()
                .child(t("game.mods.coll_installed")),
        )
        .children(rows);
    Some(card.into_any_element())
}
