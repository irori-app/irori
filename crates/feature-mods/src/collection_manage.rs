//! Installed Nexus Mods collections: how active one is in the current
//! profile, switching it, and removing it. Mods something else uses stay
//! unless the user confirms. Shared by the game's Mods tab and the store.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, Size, Styled as _, Window, div, px, rems,
    size,
};
use irori_core::GameId;
use irori_services_mods::{
    CollectionActivity, CollectionRemoval, CollectionRemovalMod, InstalledCollectionSummary,
    ModsServiceExt as _,
};
use irori_ui::backend;
use irori_ui::components::{
    CAPSULE_RADIUS, ConfirmModalSpec, ModalShellSpec, Pill, PillTone, open_confirm_modal,
    open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use crate::collection_modal::{CollectionModalStart, open_collection_modal};
use crate::game_mods::helpers::{Load, notify_success, run_reporting};

const ROW_REMS: f32 = 3.5;
const LIST_MAX_REMS: f32 = 22.0;

/// The mark of a collection in the current profile.
pub(crate) fn activity_mark(found: &InstalledCollectionSummary) -> (SharedString, PillTone) {
    match found.activity() {
        CollectionActivity::Active => (t("game.mods.coll_active"), PillTone::Success),
        CollectionActivity::Partly => (
            t_args(
                "game.mods.coll_partly",
                &[
                    ("active", &found.active.to_string()),
                    ("total", &found.switched.to_string()),
                ],
            ),
            PillTone::Warning,
        ),
        CollectionActivity::Inactive => (t("game.mods.coll_inactive"), PillTone::Neutral),
    }
}

fn button(id: (&'static str, usize), label: SharedString) -> Button {
    Button::new(id)
        .xsmall()
        .rounded(CAPSULE_RADIUS)
        .label(label)
}

/// Activate or deactivate, whichever fits, and uninstall. The views follow
/// the game's mod changes by themselves.
pub(crate) fn collection_buttons(
    game: &GameId,
    found: &InstalledCollectionSummary,
    ix: usize,
) -> Vec<AnyElement> {
    let activity = found.activity();
    let switch_button = |id: &'static str, on: bool, label: SharedString| {
        let (game, slug) = (game.clone(), found.slug.clone());
        button((id, ix), label)
            .outline()
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                switch(game.clone(), slug.clone(), on, window, cx);
            })
            .into_any_element()
    };
    let mut buttons = Vec::new();
    if found.update {
        let (game, slug) = (game.clone(), found.slug.clone());
        buttons.push(
            button(("coll-update", ix), t("game.mods.update_button"))
                .success()
                .icon(IconName::Download)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let start = CollectionModalStart::Preview {
                        slug: slug.clone(),
                        revision: None,
                    };
                    open_collection_modal(game.clone(), start, false, window, cx);
                })
                .into_any_element(),
        );
    }
    if activity != CollectionActivity::Active {
        buttons.push(switch_button("coll-on", true, t("game.mods.coll_activate")));
    }
    if activity != CollectionActivity::Inactive {
        let label = t("game.mods.coll_deactivate");
        buttons.push(switch_button("coll-off", false, label));
    }
    let (game, slug, name) = (game.clone(), found.slug.clone(), found.name.clone());
    buttons.push(
        button(("coll-remove-open", ix), t("game.mods.coll_uninstall"))
            .outline()
            .icon(IconName::Trash)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                open_collection_removal(game.clone(), slug.clone(), name.clone(), window, cx);
            })
            .into_any_element(),
    );
    buttons
}

fn switch(game: GameId, slug: String, on: bool, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    run_reporting(
        window,
        cx,
        t("game.mods.coll_switch_failed"),
        async move { b.set_collection_enabled(&game, slug, on).await },
        |kept, window, cx| {
            if kept > 0 {
                let text = t_args("game.mods.coll_kept_on", &[("count", &kept.to_string())]);
                notify_success(text, window, cx);
            }
        },
    )
    .detach();
}

/// Show what removing the collection would take away.
pub(crate) fn open_collection_removal(
    game: GameId,
    slug: String,
    name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let title = t_args("game.mods.coll_uninstall_title", &[("name", &name)]);
    let dialog = cx.new(|cx| RemovalDialog::new(game, slug, name, window, cx));
    let mut spec = ModalShellSpec::new(title, 40.0);
    spec.icon = Some((IconName::Trash, PillTone::Warning));
    open_modal_shell(
        spec,
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// Why a mod is not only this collection's, one line.
fn reason(m: &CollectionRemovalMod) -> Option<SharedString> {
    let mut parts: Vec<SharedString> = Vec::new();
    for (key, names) in [
        ("game.mods.coll_used_collections", &m.collections),
        ("game.mods.coll_used_profiles", &m.profiles),
        ("game.mods.coll_used_dependents", &m.dependents),
    ] {
        if !names.is_empty() {
            parts.push(t_args(key, &[("names", &names.join(", "))]));
        }
    }
    if m.preexisting {
        parts.push(t("game.mods.coll_preexisting"));
    }
    (!parts.is_empty()).then(|| parts.join(" · ").into())
}

pub(crate) struct RemovalDialog {
    game: GameId,
    slug: String,
    name: String,
    load: Load<Rc<CollectionRemoval>>,
    /// Ids of the mods to remove.
    picked: HashSet<String>,
    removing: bool,
    sizes: Rc<Vec<Size<Pixels>>>,
}

impl RemovalDialog {
    fn new(
        game: GameId,
        slug: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (b, id, wanted) = (backend(cx), game.clone(), slug.clone());
        let task = irori_ui::run(cx, async move {
            b.collection_removal(&id, wanted, Vec::new()).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| this.loaded(result, window, cx))
            {
                tracing::debug!(?err, "removal dialog closed before it loaded");
            }
        })
        .detach();
        Self {
            game,
            slug,
            name,
            load: Load::Loading,
            picked: HashSet::new(),
            removing: false,
            sizes: Rc::new(Vec::new()),
        }
    }

    fn loaded(
        &mut self,
        result: anyhow::Result<CollectionRemoval>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(removal) = &result {
            let by_default = removal.mods.iter().filter(|m| m.by_default());
            self.picked = by_default.map(|m| m.id.clone()).collect();
            let row = size(px(0.), window.rem_size() * ROW_REMS);
            self.sizes = Rc::new(vec![row; removal.mods.len()]);
        }
        self.load = Load::from_result(result.map(Rc::new));
        cx.notify();
    }

    /// Ticking a mod that is used elsewhere asks first.
    fn pick(&mut self, mod_id: String, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on {
            self.picked.remove(&mod_id);
            cx.notify();
            return;
        }
        let shared = self
            .load
            .ready()
            .and_then(|r| r.mods.iter().find(|m| m.id == mod_id))
            .and_then(|m| Some((m.name.clone(), reason(m)?)));
        let Some((name, why)) = shared else {
            self.picked.insert(mod_id);
            cx.notify();
            return;
        };
        let spec = ConfirmModalSpec::new(
            "coll-remove-shared",
            IconName::TriangleAlert,
            t_args("game.mods.coll_remove_shared_title", &[("name", &name)]),
            t_args("game.mods.coll_remove_shared_desc", &[("reason", &why)]),
            t("game.common.cancel"),
            t("game.mods.coll_remove_shared_ok"),
        )
        .danger(true);
        let this = cx.entity();
        open_confirm_modal(
            spec,
            Rc::new(move |_, cx| {
                this.update(cx, |this, cx| {
                    this.picked.insert(mod_id.clone());
                    cx.notify();
                });
            }),
            window,
            cx,
        );
    }

    /// Remove every mod; asks once when some are used elsewhere or were there
    /// before.
    fn remove_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(removal) = self.load.ready() else {
            return;
        };
        let mut reasons: Vec<SharedString> = removal.mods.iter().filter_map(reason).collect();
        let guarded = reasons.len();
        if guarded == 0 {
            return self.remove_everything(window, cx);
        }
        reasons.sort_unstable();
        reasons.dedup();
        reasons.truncate(6);
        let reasons: Vec<&str> = reasons.iter().map(|r| r.as_ref()).collect();
        let spec = ConfirmModalSpec::new(
            "coll-remove-all",
            IconName::TriangleAlert,
            t_args("game.mods.coll_uninstall_title", &[("name", &self.name)]),
            t_args(
                "game.mods.coll_remove_all_desc",
                &[
                    ("count", &guarded.to_string()),
                    ("reason", &reasons.join("; ")),
                ],
            ),
            t("game.common.cancel"),
            t("game.mods.coll_remove_shared_ok"),
        )
        .danger(true);
        let this = cx.entity();
        open_confirm_modal(
            spec,
            Rc::new(move |window, cx| {
                this.update(cx, |this, cx| this.remove_everything(window, cx));
            }),
            window,
            cx,
        );
    }

    fn remove_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(removal) = self.load.ready() {
            self.picked = removal.mods.iter().map(|m| m.id.clone()).collect();
        }
        self.remove(window, cx);
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing {
            return;
        }
        let Some(review) = self.load.ready().map(|r| r.mods.clone()) else {
            return;
        };
        let target = self.game.clone();
        self.removing = true;
        cx.notify();
        let (b, game, slug) = (backend(cx), self.game.clone(), self.slug.clone());
        let remove: Vec<String> = self.picked.iter().cloned().collect();
        let count = remove.len().to_string();
        let task = run_reporting(
            window,
            cx,
            t("game.mods.coll_uninstall_failed"),
            async move { b.remove_reviewed(&game, slug, remove, review).await },
            move |token, window, cx| {
                window.close_dialog(cx);
                let text = if count == "1" {
                    t("manage.mod_store.bulk_remove.done_one")
                } else {
                    t_args("game.mods.coll_uninstalled", &[("count", &count)])
                };
                irori_ui::toast::Toast::info(text)
                    .action(move |_, _, _| {
                        let game = target.clone();
                        let id = token.clone();
                        Button::new("collection-undo")
                            .primary()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Undo2)
                            .label(t("manage.mod_store.undo"))
                            .on_click(move |_, w, c| restore(game.clone(), id.clone(), w, c))
                    })
                    .push(window, cx);
            },
        );
        cx.spawn(async move |this, cx| {
            if !task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.removing = false;
                    cx.notify();
                })
            {
                tracing::debug!(?err, "removal dialog closed before the failure");
            }
        })
        .detach();
    }

    fn rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(removal) = self.load.ready().cloned() else {
            return Vec::new();
        };
        range
            .filter_map(|ix| Some(self.row(ix, removal.mods.get(ix)?, cx)))
            .collect()
    }

    fn row(&self, ix: usize, m: &CollectionRemovalMod, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (note, color) = match reason(m) {
            Some(why) => (why, c.danger),
            None => (t("game.mods.coll_only_here"), c.muted),
        };
        let mod_id = m.id.clone();
        h_flex()
            .w_full()
            .h(rems(ROW_REMS))
            .px_3()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(c.hairline)
            .child(
                Checkbox::new(("coll-remove", ix))
                    .checked(self.picked.contains(&m.id))
                    .on_change(cx.listener(move |this, on: &bool, window, cx| {
                        this.pick(mod_id.clone(), *on, window, cx);
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_sm().child(m.name.clone()))
                    .child(div().truncate().text_xs().text_color(color).child(note)),
            )
            .children(
                m.in_use()
                    .then(|| Pill::tonal(t("game.mods.coll_shared"), PillTone::Warning)),
            )
            .into_any_element()
    }

    fn render_choice(&self, removal: &CollectionRemoval, cx: &mut Context<Self>) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        let count = removal.mods.len();
        let picked = self.picked.len();
        let in_use = removal
            .mods
            .iter()
            .filter(|m| m.in_use() && self.picked.contains(&m.id))
            .count();
        let all_label = t_args(
            "game.mods.coll_remove_all",
            &[("count", &count.to_string())],
        );
        let label = match picked {
            0 => t("game.mods.coll_forget"),
            1 => t("manage.mod_store.bulk_remove.confirm_cta_one"),
            n if n == count => all_label.clone(),
            n => t_args(
                "game.mods.coll_uninstall_count",
                &[("count", &n.to_string())],
            ),
        };
        let everything = (picked < count).then(|| {
            Button::new("coll-uninstall-all")
                .small()
                .outline()
                .rounded(CAPSULE_RADIUS)
                .label(all_label)
                .disabled(self.removing)
                .on_click(cx.listener(|this, _, w, cx| this.remove_all(w, cx)))
        });
        let warning = (in_use > 0).then(|| {
            div()
                .rounded_lg()
                .p_3()
                .bg(c.danger.opacity(0.09))
                .text_sm()
                .text_color(c.danger)
                .child(t_args(
                    "game.mods.coll_uninstall_in_use",
                    &[("count", &in_use.to_string())],
                ))
        });
        let list = v_virtual_list(
            cx.entity(),
            "coll-uninstall",
            self.sizes.clone(),
            |this, range, _, cx| this.rows(range, cx),
        )
        .size_full();
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("game.mods.coll_uninstall_intro")),
            )
            .child(
                surface_box(cx)
                    .id("coll-uninstall-box")
                    .w_full()
                    .h(rems((ROW_REMS * count as f32).min(LIST_MAX_REMS)))
                    .overflow_hidden()
                    .child(list),
            )
            .children(warning)
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .children(everything)
                    .child(
                        Button::new("coll-uninstall-go")
                            .small()
                            .danger()
                            .icon(IconName::Trash)
                            .rounded(CAPSULE_RADIUS)
                            .label(label)
                            .loading(self.removing)
                            .on_click(cx.listener(|this, _, w, cx| this.remove(w, cx))),
                    ),
            )
    }
}

impl Render for RemovalDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        match &self.load {
            Load::Idle | Load::Loading => div()
                .text_sm()
                .text_color(c.muted)
                .child(t("game.mods.loading")),
            Load::Failed(e) => div().text_sm().text_color(c.danger).child(e.clone()),
            Load::Ready(removal) => {
                let removal = removal.clone();
                self.render_choice(&removal, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests;

pub(crate) fn restore(game: GameId, token: String, w: &mut Window, cx: &mut App) {
    let b = backend(cx);
    run_reporting(
        w,
        cx,
        t("game.mods.coll_switch_failed"),
        async move { b.restore_collection(&game, token).await },
        |(), w, cx| notify_success(t("manage.mod_store.restored"), w, cx),
    )
    .detach();
}
