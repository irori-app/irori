//! Desktop-only preview of a collection as local edits. The worker never receives a selection.
use super::*;
use gpui_kit::{
    component::{WindowExt as _, h_flex, switch::Switch},
    div,
};
use irori_services::UserData;
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, open_modal_shell};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Category,
    Developer,
    Publisher,
}
#[derive(Clone)]
struct Suggestion {
    key: String,
    title: String,
    title_value: Option<String>,
    selected: bool,
}
#[derive(Clone, Debug)]
struct Patch {
    key: String,
    before: Option<String>,
    after: String,
    created_category: bool,
}
struct Review {
    source: String,
    category: String,
    metadata_field: Option<Field>,
    revision: u64,
    field: Field,
    games: Vec<Suggestion>,
    preview: Vec<Patch>,
    undo: Option<Vec<Patch>>,
    busy: bool,
    page: usize,
    stale: bool,
}

fn previous(d: &UserData, field: Field, key: &str, name: &str) -> Option<String> {
    match field {
        Field::Category => d
            .categories
            .get(name)
            .filter(|ids| ids.contains(key))
            .map(|_| name.to_owned()),
        Field::Developer => d.overrides.get(key)?.developer.clone(),
        Field::Publisher => d.overrides.get(key)?.publisher.clone(),
    }
}
fn apply(d: &mut UserData, field: Field, patches: Vec<Patch>, undo: bool) -> Vec<Patch> {
    let mut changed = Vec::new();
    // A review targets just one category. Keep pre-existing empty categories on undo.
    let new_category = field == Field::Category
        && !undo
        && patches
            .first()
            .is_some_and(|p| !d.categories.contains_key(&p.after));
    for mut p in patches {
        let expected = if undo {
            Some(&p.after)
        } else {
            p.before.as_ref()
        };
        if d.hidden.contains(&p.key) || previous(d, field, &p.key, &p.after).as_ref() != expected {
            continue;
        }
        let value = if undo {
            p.before.clone()
        } else {
            Some(p.after.clone())
        };
        if field == Field::Category {
            if undo {
                if let Some(ids) = d.categories.get_mut(&p.after) {
                    ids.remove(&p.key);
                    if p.created_category && ids.is_empty() {
                        d.categories.remove(&p.after);
                    }
                }
            } else {
                p.created_category = new_category;
                d.categories
                    .entry(p.after.clone())
                    .or_default()
                    .insert(p.key.clone());
            }
        } else {
            let row = d.overrides.entry(p.key.clone()).or_default();
            if field == Field::Developer {
                row.developer = value;
            } else {
                row.publisher = value;
            }
            if *row == Default::default() {
                d.overrides.remove(&p.key);
            }
        }
        changed.push(p);
    }
    changed
}

pub(super) fn review_control(source: &str, id: &str, cx: &App) -> AnyElement {
    if irori_ui::models::viewer_mode(cx) || is_ext_suppressed(cx) {
        return div().into_any_element();
    }
    let (source, id) = (source.to_owned(), id.to_owned());
    gpui_kit::component::button::Button::new(ElementId::Name(
        format!("local-review-{source}-{id}").into(),
    ))
    .label(t("settings.addons.workshop.review"))
    .on_click(move |_, w, cx| open_review(&source, &id, w, cx))
    .into_any_element()
}

fn open_review(source: &str, id: &str, w: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) || is_ext_suppressed(cx) {
        return;
    }
    let (_, collections) = crate::ext_collections::current_with_rev(cx);
    let Some(entry) = collections
        .iter()
        .find(|c| c.ext_id == source && c.id == id)
    else {
        return;
    };
    let b = backend(cx);
    let revision = b.ext_host.extension_revision();
    let user = b.userdata.snapshot();
    let library = b.library();
    let games = library
        .games
        .iter()
        .filter_map(|g| {
            if g.store_hidden {
                return None;
            }
            let key = g.id().key();
            (entry.game_keys.contains(&key) && !user.hidden.contains(&key)).then(|| Suggestion {
                title: g.title.clone(),
                title_value: entry.values.get(&key).cloned(),
                key,
                selected: false,
            })
        })
        .take(100)
        .collect();
    let name = entry.name.clone();
    let panel = cx.new(|_| Review {
        source: source.to_owned(),
        category: name.clone(),
        metadata_field: match id {
            "developer" => Some(Field::Developer),
            "publisher" => Some(Field::Publisher),
            _ => None,
        },
        revision,
        field: Field::Category,
        games,
        preview: Vec::new(),
        undo: None,
        busy: false,
        page: 0,
        stale: false,
    });
    panel.update(cx, |s, cx| s.rebuild_edits(cx));
    open_modal_shell(
        ModalShellSpec {
            title: format!("{} · {source}", t("settings.addons.workshop.review")).into(),
            width_rems: 40.,
            scroll: Some(("suggestions".into(), 27.)),
            ..Default::default()
        },
        Rc::new(move |_, _| panel.clone().into_any_element()),
        None,
        w,
        cx,
    );
}

impl Review {
    fn rebuild_edits(&mut self, cx: &mut Context<Self>) {
        let user = backend(cx).userdata.snapshot();
        self.preview = self
            .games
            .iter()
            .filter_map(|game| {
                let after = if self.field == Field::Category {
                    self.category.clone()
                } else {
                    game.title_value.clone()?
                };
                let before = previous(&user, self.field, &game.key, &after);
                (before.as_ref() != Some(&after)).then(|| Patch {
                    key: game.key.clone(),
                    before,
                    after,
                    created_category: false,
                })
            })
            .collect();
        self.page = 0;
        for g in &mut self.games {
            g.selected = false;
        }
        cx.notify();
    }

    fn commit_edits(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || is_ext_suppressed(cx) || irori_ui::models::viewer_mode(cx) {
            return;
        }
        let undo = self.undo.is_some();
        let edits: Vec<_> = self.undo.clone().unwrap_or_else(|| {
            self.preview
                .iter()
                .filter(|p| self.games.iter().any(|g| g.selected && g.key == p.key))
                .cloned()
                .collect()
        });
        if edits.is_empty() {
            return;
        }
        let rev = self.revision;
        let ext = self.source.clone();
        let b = backend(cx);
        let field = self.field;
        self.busy = true;
        cx.notify();
        let task = run(cx, async move {
            let copy = b.clone();
            b.spawn_blocking(move || {
                let host = &copy.ext_host;
                let mut changed = Vec::new();
                let library = copy.library();
                let visible: HashSet<_> = library
                    .games
                    .iter()
                    .filter(|g| !g.store_hidden)
                    .map(|g| g.id().key())
                    .collect();
                let edits: Vec<_> = edits
                    .into_iter()
                    .filter(|p| visible.contains(&p.key))
                    .collect();
                copy.userdata.update_if(None, |d| {
                    if !undo
                        && (host.is_suppressed()
                            || host.extension_revision() != rev
                            || !host.enabled_extensions().contains(&ext))
                    {
                        return false;
                    }
                    changed = apply(d, field, edits, undo);
                    !changed.is_empty()
                });
                Ok(changed)
            })
            .await?
        });
        cx.spawn_in(w, async move |this, cx| {
            let res: anyhow::Result<Vec<Patch>> = task.await;
            if let Err(e) = this.update_in(cx, move |s, w, cx| {
                s.busy = false;
                match res {
                    Ok(edits) if !undo && !edits.is_empty() => s.undo = Some(edits),
                    Ok(changes) => {
                        s.stale = changes.is_empty();
                        s.undo = None;
                        s.rebuild_edits(cx);
                    }
                    Err(e) => toast::notify_error(t("settings.addons.workshop.review"), &e, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!("review closed: {e}");
            }
        })
        .detach();
    }
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_2();
        if self.busy {
            return body.child(t("shell.addons.slot.loading"));
        }
        if let Some(changes) = &self.undo {
            return body
                .child(format!("✓ {} · {}", self.category, changes.len()))
                .child(
                    CapsuleBtn::outline("undo-changes", t("ui.diagnostics.undo"))
                        .on_press(cx.listener(|s, _, w, cx| s.commit_edits(w, cx))),
                );
        }
        let mut modes = h_flex().gap_1().flex_wrap();
        for (field, label) in [
            (Field::Category, "library.smart.quick.category"),
            (Field::Developer, "library.metadata.developer"),
            (Field::Publisher, "library.metadata.publisher"),
        ] {
            if field != Field::Category
                && (self.metadata_field != Some(field)
                    || self.games.iter().all(|g| g.title_value.is_none()))
            {
                continue;
            }
            let button = CapsuleBtn::outline(label, t(label))
                .off(field == self.field)
                .on_press(cx.listener(move |s, _, _, cx| {
                    s.field = field;
                    s.rebuild_edits(cx);
                }));
            modes = modes.child(button);
        }
        body = body.child(modes);
        if self.stale {
            body = body.child(t("addons.mix.missing"));
        }
        if self.preview.is_empty() {
            return body.child(t("addons.widgets.empty"));
        }
        for (n, p) in self.preview.iter().enumerate().skip(self.page * 6).take(6) {
            let Some((i, g)) = self.games.iter().enumerate().find(|(_, g)| g.key == p.key) else {
                continue;
            };
            let change = format!("{} → {}", p.before.as_deref().unwrap_or("∅"), p.after);
            body = body.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        Switch::new(ElementId::Name(format!("choose-{n}").into()))
                            .checked(g.selected)
                            .on_click(cx.listener(move |s, on, _, cx| {
                                s.games[i].selected = *on;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_sm()
                            .truncate()
                            .child(g.title.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .whitespace_normal()
                            .child(change),
                    ),
            );
        }
        let count = self.games.iter().filter(|g| g.selected).count();
        let mut actions = h_flex().gap_2().flex_wrap().child(
            CapsuleBtn::primary(
                "apply-edits",
                format!("{} · {count}", t("settings.addons.action.apply")).into(),
            )
            .off(count == 0)
            .on_press(cx.listener(|s, _, w, cx| s.commit_edits(w, cx))),
        );
        if self.preview.len() > 6 {
            actions = actions.child(
                CapsuleBtn::outline("next-edits", t("settings.addons.workshop.next")).on_press(
                    cx.listener(|s, _, _, cx| {
                        s.page = (s.page + 1) % s.preview.len().div_ceil(6);
                        cx.notify();
                    }),
                ),
            );
        }
        body.child(actions).child(
            CapsuleBtn::ghost("cancel-edits", t("settings.addons.action.close"))
                .on_press(|_, w, cx| w.close_dialog(cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversal_skips_newer_user_changes_hidden_games_and_existing_categories() {
        let mut d = UserData::default();
        let patches = |name: &str| {
            ["a", "b", "c"]
                .into_iter()
                .map(|id| Patch {
                    key: id.into(),
                    before: None,
                    after: name.into(),
                    created_category: false,
                })
                .collect()
        };
        d.hidden.insert("b".into());
        d.categories
            .entry("First".into())
            .or_default()
            .insert("c".into());
        let edits = apply(&mut d, Field::Category, patches("First"), false);
        assert_eq!(edits.len(), 1);
        apply(&mut d, Field::Category, edits, true);
        assert_eq!(d.categories["First"].len(), 1);
        let edits = apply(&mut d, Field::Category, patches("Fresh"), false);
        assert_eq!(d.categories["Fresh"].len(), 2);
        apply(&mut d, Field::Category, edits, true);
        assert!(!d.categories.contains_key("Fresh"));
        let edits = apply(&mut d, Field::Publisher, patches("Demo"), false);
        d.overrides.get_mut("a").unwrap().publisher = Some("Later".into());
        assert_eq!(apply(&mut d, Field::Publisher, edits, true).len(), 1);
        assert_eq!(d.overrides["a"].publisher.as_deref(), Some("Later"));
        assert!(!d.overrides.contains_key("c"));
    }
}
