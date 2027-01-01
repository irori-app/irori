//! Edit a bounded local list. Nothing changes on disk until Apply.
mod comparison;
mod exchange;
mod mix;
mod routing;
mod scenes;
use super::{PackSlotKind, apply_pack_slots_live, panel::PackSlotsPanel, slot_label};
use crate::scene_controls::Offers;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
    component::{
        ActiveTheme as _, WindowExt as _, h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div,
};
use irori_packs::composition::PackAssetFlags;
use irori_settings_schema::settings::{MAX_THEME_PROFILES, ProfilePolicy, ThemeProfile};
use irori_ui::{
    backend,
    components::{
        CapsuleBtn, CapsuleBtnExt as _, CapsuleBtnVariant, ModalShellSpec, modal_footer,
        open_modal_shell,
    },
    i18n::{language, t},
    toast::{notify_error, notify_success},
};
use std::{collections::BTreeMap, rc::Rc};

#[derive(Clone)]
struct Presets {
    current: ThemeProfile,
    alternate: Option<ThemeProfile>,
    saved: Vec<ThemeProfile>,
    entries: Vec<ThemeProfile>,
    selected: Option<usize>,
}

impl Presets {
    fn selected(&self) -> &ThemeProfile {
        self.selected
            .and_then(|i| self.entries.get(i))
            .or(self.alternate.as_ref())
            .unwrap_or(&self.current)
    }

    fn try_on(&mut self, alternate: ThemeProfile) {
        self.selected = None;
        self.alternate = Some(alternate);
    }

    fn can_name(&self, name: &str, skip: Option<usize>) -> bool {
        ThemeProfile::valid_name(name)
            && self
                .entries
                .iter()
                .enumerate()
                .all(|(i, p)| Some(i) == skip || p.name.to_lowercase() != name.to_lowercase())
    }

    fn change(&mut self, action: &str, name: &str) {
        let name = name.trim();
        if action == "new" && self.entries.len() < MAX_THEME_PROFILES && self.can_name(name, None) {
            let mut profile = self.selected().clone();
            profile.name = name.to_owned();
            self.alternate = None;
            self.selected = Some(self.entries.len());
            self.entries.push(profile);
        } else if let Some(i) = self.selected.filter(|i| *i < self.entries.len()) {
            match action {
                "rename" if self.can_name(name, Some(i)) => self.entries[i].name = name.to_owned(),
                "update" => {
                    let mut saved = self.current.clone();
                    saved.name.clone_from(&self.entries[i].name);
                    self.entries[i] = saved;
                }
                "delete" => {
                    self.entries.remove(i);
                    self.alternate = None;
                    self.selected = None;
                }
                _ => {}
            }
        }
    }

    fn changed(&self) -> bool {
        self.entries != self.saved || self.switches_look()
    }

    fn switches_look(&self) -> bool {
        if self.selected.is_none() && self.alternate.is_none() {
            return false;
        }
        let mut selected = self.selected().clone();
        selected.name.clone_from(&self.current.name);
        selected != self.current
    }
}

type PackChoices = BTreeMap<String, (String, PackAssetFlags)>;

struct Dialog {
    list: Presets,
    mixing: Option<String>,
    comparing: Option<AnyView>,
    review: Option<std::sync::Arc<irori_packs::share::profile::Review>>,
    imported: Option<u64>,
    linked: bool,
    original_policy: ProfilePolicy,
    routes: BTreeMap<String, String>,
    autosave: bool,
    packs: PackChoices,
    offers: Offers,
    expanded: Option<&'static str>,
    name: Entity<InputState>,
    busy: bool,
    _watch: gpui_kit::Subscription,
}

pub(super) fn button(cx: &Context<PackSlotsPanel>, disabled: bool) -> AnyElement {
    let mut row = h_flex().w_full().gap_2().flex_wrap();
    for (id, label, quick) in [
        ("mix-try", "manage.addons.catalog.try_pack", true),
        ("mix-profiles", "addons.mix.title", false),
    ] {
        let owner = cx.entity();
        row = row.child(
            CapsuleBtn::outline(id, t(label))
                .debug(id)
                .off(disabled || !super::can_edit_appearance(&backend(cx), cx))
                .on_press(move |_, w, cx| {
                    if !super::can_edit_appearance(&backend(cx), cx) {
                        return;
                    }
                    let state = &owner.read(cx).state;
                    let lang = language();
                    let packs = state
                        .installed_packs
                        .iter()
                        .map(|p| {
                            let id = &p.manifest.id;
                            (
                                id.clone(),
                                (
                                    p.manifest.localized_name(&lang).to_owned(),
                                    state.pack_assets.get(id).cloned().unwrap_or_default(),
                                ),
                            )
                        })
                        .collect();
                    let view = open_profiles(packs, owner.read(cx).scenes.clone(), w, cx);
                    if quick {
                        view.update(cx, |d, cx| {
                            d.mix();
                            cx.notify();
                        });
                    }
                }),
        );
    }
    row.into_any_element()
}

fn open_profiles(
    packs: PackChoices,
    offers: Offers,
    w: &mut Window,
    cx: &mut App,
) -> Entity<Dialog> {
    let ui = &backend(cx).settings.app().ui;
    let saved = ui.theme_profiles.clone();
    let current = ThemeProfile::capture(t("ui.exe_picker.badge_current").to_string(), ui);
    let original_policy = ui.profile_policy.clone();
    let selected = saved.iter().position(|p| {
        original_policy.active.as_ref() == Some(&p.name)
            && *p == ThemeProfile::capture(p.name.clone(), ui)
    });
    let list = Presets {
        alternate: None,
        current,
        saved: saved.clone(),
        entries: saved,
        selected,
    };
    let name = cx.new(|cx| InputState::new(w, cx).placeholder(t("bigpicture.ach.sort_name")));
    let focus = name.focus_handle(cx);
    let view = cx.new(|cx| Dialog {
        routes: original_policy.routes.clone(),
        autosave: original_policy.autosave,
        mixing: None,
        comparing: None,
        review: None,
        imported: None,
        linked: selected.is_some(),
        original_policy,
        _watch: cx.observe(&name, |_, _, cx| cx.notify()),
        name,
        packs,
        offers,
        expanded: None,
        list,
        busy: false,
    });
    let body = view.clone();
    let actions = view.clone();
    open_modal_shell(
        ModalShellSpec {
            title: t("addons.mix.title"),
            width_rems: 40.,
            scroll: Some(("profiles-scroll".into(), 26.)),
            ..Default::default()
        },
        Rc::new(move |_, _| body.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            let d = actions.read(cx);
            let next = actions.clone();
            modal_footer(
                None,
                vec![
                    CapsuleBtn::ghost("mix-cancel", t("settings.addons.action.cancel"))
                        .md()
                        .debug("mix-cancel")
                        .off(d.busy)
                        .on_press(|_, w, cx| w.close_dialog(cx))
                        .into_any_element(),
                    CapsuleBtn::primary("mix-apply", t("ui.settings_transfer.apply"))
                        .md()
                        .debug("mix-apply")
                        .busy(d.busy)
                        .off(d.busy || d.review.is_some() || !d.changed())
                        .on_press(move |_, w, cx| next.update(cx, |d, cx| d.commit(w, cx)))
                        .into_any_element(),
                ],
                cx,
            )
        })),
        w,
        cx,
    );
    w.defer(cx, move |w, cx| focus.focus(w, cx));
    view
}

impl Dialog {
    fn compare_button(&self, cx: &Context<Self>) -> AnyElement {
        let owner = cx.entity();
        let can_compare = irori_ui::hooks::studio::hooks(cx)
            .is_some_and(|h| h.compare_prepare.is_some() && h.compare_mount.is_some());

        CapsuleBtn::outline("mix-compare", t("addons.studio.compare"))
            .md()
            .debug("mix-compare")
            .off(self.busy || !can_compare)
            .on_press(move |_, w, cx| {
                owner.update(cx, |d, cx| {
                    let Some(prepare_fn) =
                        irori_ui::hooks::studio::hooks(cx).and_then(|h| h.compare_prepare)
                    else {
                        return;
                    };
                    let prepare = prepare_fn(d.list.current.clone(), d.list.selected().clone(), cx);
                    d.transfer(w, cx, prepare, |d, pair, w, cx| {
                        d.comparing = irori_ui::hooks::studio::hooks(cx)
                            .and_then(|h| h.compare_mount)
                            .map(|mount| mount(pair, w, cx));
                    });
                })
            })
            .into_any_element()
    }

    fn policy(&self) -> ProfilePolicy {
        let active = self
            .list
            .selected
            .and_then(|i| self.list.entries.get(i))
            .map(|p| p.name.clone());
        ProfilePolicy {
            routes: self.routes.clone(),
            autosave: active.is_some() && self.autosave,
            active,
        }
    }

    fn changed(&self) -> bool {
        self.list.changed()
            || self.routes != self.original_policy.routes
            || (self.linked || self.list.selected.is_some())
                && self.policy() != self.original_policy
    }

    fn commit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let backend = backend(cx);
        if self.busy || self.review.is_some() || !self.changed() {
            return;
        }
        if self
            .imported
            .is_some_and(|revision| revision != backend.packs.inventory_revision())
            || !super::can_edit_appearance(&backend, cx)
        {
            notify_error(
                t("addons.mix.title"),
                &anyhow::anyhow!("{}", t("addons.mix.conflict")),
                w,
                cx,
            );
            return;
        }
        // Saving, duplicating and renaming must not reopen any assets.
        let switch_look = self.list.switches_look();
        let switch_assets = self.list.current.slots != self.list.selected().slots;
        let values = self.list.clone();
        let original_policy = self.original_policy.clone();
        let policy = self.policy();
        self.busy = true;
        cx.notify();
        let conflict = t("addons.mix.conflict");
        let task = super::save_appearance(cx, move |ui| {
            if ui.profile_policy != original_policy
                || ui.theme_profiles != values.saved
                || ThemeProfile::capture(values.current.name.clone(), ui) != values.current
            {
                anyhow::bail!("{conflict}");
            }
            values.selected().restore(ui);
            ui.theme_profiles = values.entries;
            ui.profile_policy = policy;
            Ok(())
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            if let Err(err) = cx.update(|w, cx| {
                if switch_look && result.is_ok() {
                    let ui = &backend.settings.app().ui;
                    if switch_assets {
                        apply_pack_slots_live(
                            &backend,
                            irori_ui::hooks::pack_apply_callbacks(cx),
                            ui.pack_slots.clone(),
                            w,
                            cx,
                        );
                    }
                    irori_ui::theme::apply(ui, Some(w), cx);
                    cx.refresh_windows();
                }
                if let Err(err) = this.update(cx, |d, cx| {
                    d.busy = false;
                    if let Err(err) = result {
                        notify_error(t("addons.mix.title"), &err, w, cx);
                        cx.notify();
                    } else {
                        w.close_dialog(cx);
                        notify_success(t("addons.mix.title"), w, cx);
                    }
                }) {
                    tracing::debug!("appearance profile editor closed: {err:#}");
                }
            }) {
                tracing::debug!("appearance profile window closed: {err:#}");
            }
        })
        .detach();
    }
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(sheet) = &self.comparing {
            let back = cx.entity();
            return v_flex()
                .w_full()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            CapsuleBtn::outline("mix-return", t("ui.settings_transfer.back"))
                                .md()
                                .debug("mix-return")
                                .on_press(move |_, _, cx| {
                                    back.update(cx, |d, cx| {
                                        d.comparing = None;
                                        cx.notify();
                                    })
                                }),
                        )
                        .child(format!(
                            "{} → {}",
                            self.list.current.name,
                            self.list.selected().name
                        )),
                )
                .child(sheet.clone())
                .into_any_element();
        }
        if let Some(review) = &self.review {
            return self.review_copy(review, cx);
        }
        if let Some(id) = &self.mixing {
            return self.mixer(id, cx);
        }
        let mut chips = h_flex().w_full().gap_1().flex_wrap();
        for (i, p) in std::iter::once((None, &self.list.current)).chain(
            self.list
                .entries
                .iter()
                .enumerate()
                .map(|(i, p)| (Some(i), p)),
        ) {
            let id = format!("mix-choice-{}", i.map_or(0, |i| i + 1));
            let label: SharedString = p.name.clone().into();
            let key = ElementId::Name(id.clone().into());
            let active = i == self.list.selected && self.list.alternate.is_none();
            let mut btn = CapsuleBtn::new(
                key,
                if active {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
            );
            btn.label = Some(label);
            btn.toggled = Some(active);
            let owner = cx.entity();
            chips = chips.child(btn.md().debug(id).off(self.busy).on_press(move |_, w, cx| {
                owner.update(cx, |d, cx| {
                    d.expanded = None;
                    d.list.alternate = None;
                    d.list.selected = i;
                    d.name
                        .update(cx, |input, cx| input.set_value(String::new(), w, cx));
                    cx.notify();
                })
            }));
        }
        if self.list.switches_look() {
            chips = chips.child(self.compare_button(cx));
        }
        if let Some(previous) = backend(cx).settings.app().ui.previous_look.clone() {
            let owner = cx.entity();
            let label = t("ui.settings_transfer.undo");
            chips = chips.child(
                CapsuleBtn::outline("mix-undo", label.clone())
                    .md()
                    .debug("mix-undo")
                    .off(self.busy)
                    .on_press(move |_, _, cx| {
                        owner.update(cx, |d, cx| {
                            let mut pending = (*previous).clone();
                            pending.name = label.to_string();
                            d.list.try_on(pending);
                            d.expanded = None;
                            cx.notify();
                        })
                    }),
            );
        }
        if self.list.selected.is_some() {
            let owner = cx.entity();
            let key = "mix-autosave";
            let mut follow = CapsuleBtn::new(
                key.into(),
                if self.autosave {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
            );
            follow.label = Some(t("addons.mix.autosave"));
            follow.toggled = Some(self.autosave);
            chips = chips.child(
                follow
                    .md()
                    .debug(key)
                    .off(self.busy)
                    .on_press(move |_, _, cx| {
                        owner.update(cx, |d, cx| {
                            d.autosave = !d.autosave;
                            cx.notify();
                        })
                    }),
            );
        }
        let input = self.name.read(cx).value().to_string();
        let name = input.trim();
        let full = self.list.entries.len() >= MAX_THEME_PROFILES;
        let mut actions = h_flex().gap_1().flex_wrap().w_full();
        for (action, key, off) in [
            (
                "new",
                "addons.mix.save_as",
                full || !self.list.can_name(name, None),
            ),
            (
                "rename",
                "addons.mix.rename",
                !self.list.can_name(name, self.list.selected) || name == self.list.selected().name,
            ),
            ("update", "addons.mix.update", false),
            (
                "delete",
                "addons.scene.block.library.categories.delete",
                false,
            ),
        ] {
            if self.list.selected.is_none() && action != "new" {
                continue;
            }
            let owner = cx.entity();
            let id = format!("mix-{action}");
            actions = actions.child(
                CapsuleBtn::outline(action, t(key))
                    .md()
                    .debug(id)
                    .off(off || self.busy)
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |d, cx| {
                            let value = d.name.read(cx).value().to_string();
                            d.manage(action, &value);
                            d.name
                                .update(cx, |input, cx| input.set_value(String::new(), w, cx));
                            cx.notify();
                        })
                    }),
            );
        }
        let management = v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.name).disabled(self.busy)),
                    )
                    .child(format!(
                        "{} / {}",
                        self.list.entries.len(),
                        MAX_THEME_PROFILES
                    )),
            )
            .child(actions);
        let top = v_flex()
            .gap_2()
            .w_full()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("addons.mix.hint")),
            )
            .child(chips)
            .child(self.profile_actions(cx));
        let scenes = self.review_scenes(cx);
        let body = if self.expanded.is_some() {
            top.children(scenes).child(management)
        } else {
            top.child(management).children(scenes)
        };
        body.child(self.selection(cx))
            .child(self.exchange(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;

/// Reuse profile editing for installed resources and Studio's freshly validated copy.
/// Selecting the proposed profile never writes the live settings.
pub(crate) fn studio_mix(
    copy: Option<irori_ui::hooks::studio::StudioCopy>,
    w: &mut Window,
    cx: &mut App,
) {
    if !super::can_edit_appearance(&backend(cx), cx) || irori_ui::models::viewer_mode(cx) {
        return;
    }
    let task = super::load_packs_snapshot(cx);
    w.spawn(cx, async move |cx| {
        let snapshot = task.await;
        if let Err(err) = cx.update(|w, cx| {
            if !super::can_edit_appearance(&backend(cx), cx) || irori_ui::models::viewer_mode(cx) {
                return;
            }
            let Some(snapshot) = snapshot else {
                irori_ui::toast::notify_warning(t("settings.addons.packs.apply_failed"), w, cx);
                return;
            };
            let lang = language();
            let packs = snapshot
                .packs
                .iter()
                .map(|p| {
                    let key = &p.manifest.id;
                    (
                        key.clone(),
                        (
                            p.manifest.localized_name(&lang).to_string(),
                            snapshot.assets.get(key).cloned().unwrap_or_default(),
                        ),
                    )
                })
                .collect();
            let view = open_profiles(packs, snapshot.scenes, w, cx);
            view.update(cx, |d, cx| {
                d.mix();
                if let Some(copy) = copy {
                    d.mix_copy(copy);
                }
                cx.notify();
            });
        }) {
            tracing::debug!("Studio closed before the mixer opened: {err:#}");
        }
    })
    .detach();
}
