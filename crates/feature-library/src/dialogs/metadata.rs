//! "Edit details…": the developer, publisher and genres of one game or of
//! every picked game at once, kept as the user's overrides
//! (`UserDataService::set_metadata`) that win over the stores' and travel
//! with sync. A field the picked games share shows its value; one they
//! differ in starts empty and is only changed when typed into. Emptying a
//! field, or "Use the stores' details", gives it back to the stores.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Sizable as _, WindowExt as _, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Window,
};
use irori_core::{GameId, GameInfo, MetadataEdit};
use irori_ui::components::close_modal_button;
use irori_ui::i18n::{t, t_args};
use irori_ui::toast::Toast;
use irori_ui::{backend, models};

use super::collection_look::capsule_input;
use super::{
    CapsuleBtnExt as _, field_block, footer_bar, ghost_btn, labeled_input, open_modal, primary_btn,
    text,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Shared {
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Option<String>,
}

fn genres_text(genres: &[String]) -> String {
    genres.join(", ")
}

fn genres_of(text: &str) -> Vec<String> {
    text.split([',', ';'])
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn shared(games: &[Arc<GameInfo>]) -> Shared {
    fn same(mut values: impl Iterator<Item = String>) -> Option<String> {
        let first = values.next()?;
        values.all(|v| v == first).then_some(first)
    }
    Shared {
        developer: same(
            games
                .iter()
                .map(|g| g.developer.clone().unwrap_or_default()),
        ),
        publisher: same(
            games
                .iter()
                .map(|g| g.publisher.clone().unwrap_or_default()),
        ),
        genres: same(games.iter().map(|g| genres_text(&g.genres))),
    }
}

pub(crate) fn edit_from(
    before: &Shared,
    developer: &str,
    publisher: &str,
    genres: &str,
) -> MetadataEdit {
    let changed = |before: &Option<String>, now: &str| match before {
        Some(b) => b.trim() != now.trim(),
        None => !now.trim().is_empty(),
    };
    let text = |now: &str| Some(now.trim().to_string()).filter(|s| !s.is_empty());
    MetadataEdit {
        developer: changed(&before.developer, developer).then(|| text(developer)),
        publisher: changed(&before.publisher, publisher).then(|| text(publisher)),
        genres: changed(&before.genres, genres).then(|| {
            let list = genres_of(genres);
            (!list.is_empty()).then_some(list)
        }),
    }
}

pub fn open_metadata_dialog(ids: Vec<GameId>, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    if ids.is_empty() {
        return;
    }
    let games: Vec<Arc<GameInfo>> = {
        let library = models(cx).library.read(cx);
        ids.iter()
            .filter_map(|id| library.snapshot.get(id).cloned())
            .collect()
    };
    let heading = match games.as_slice() {
        [one] => t_args("library.metadata.title_one", &[("title", &one.title)]),
        _ => t_args(
            "library.metadata.title_other",
            &[("count", &ids.len().to_string())],
        ),
    };
    let dialog = cx.new(|cx| MetadataDialog::new(ids, shared(&games), window, cx));
    open_modal(heading, 30.0, dialog, window, cx);
}

struct MetadataDialog {
    ids: Vec<GameId>,
    before: Shared,
    developer: Entity<InputState>,
    publisher: Entity<InputState>,
    genres: Entity<InputState>,
    saving: bool,
}

impl MetadataDialog {
    fn new(ids: Vec<GameId>, before: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |value: &Option<String>, w: &mut Window, cx: &mut Context<Self>| {
            let ph = if value.is_some() {
                t("library.metadata.none")
            } else {
                t("library.metadata.mixed")
            };
            labeled_input(ph, value.clone(), w, cx)
        };
        Self {
            developer: input(&before.developer, window, cx),
            publisher: input(&before.publisher, window, cx),
            genres: input(&before.genres, window, cx),
            ids,
            before,
            saving: false,
        }
    }

    fn save(&mut self, edit: MetadataEdit, window: &mut Window, cx: &mut Context<Self>) {
        if edit.is_empty() {
            window.close_dialog(cx);
            return;
        }
        self.saving = true;
        cx.notify();
        let (b, ids) = (backend(cx), self.ids.clone());
        let (count, before) = (ids.len(), b.userdata.capture(&ids));
        let task = irori_ui::run(cx, async move {
            let writer = b.clone();
            b.spawn_blocking(move || writer.userdata.set_metadata(&ids, &edit))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        let msg = if count == 1 {
                            t("library.metadata.saved_one")
                        } else {
                            t_args(
                                "library.metadata.saved_other",
                                &[("count", &count.to_string())],
                            )
                        };
                        let before = before.clone();
                        window.push_notification(
                            Toast::success(msg)
                                .action(move |_, _, cx| {
                                    let (note, before) = (cx.entity().downgrade(), before.clone());
                                    Button::new("bulk-metadata-undo")
                                        .label(t("library.bulk.undo"))
                                        .small()
                                        .rounded_full()
                                        .on_click(move |_, window, cx| {
                                            let (b, before) = (backend(cx), before.clone());
                                            irori_ui::state::run_infallible(cx, async move {
                                                b.userdata.restore(&before)
                                            })
                                            .detach();
                                            let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                                        })
                                })
                                .autohide(true)
                                .build(cx),
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(
                        Toast::error(format!("{e:#}"))
                            .title(t("library.metadata.failed"))
                            .build(cx),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn entered(&self, cx: &App) -> MetadataEdit {
        edit_from(
            &self.before,
            &text(&self.developer, cx),
            &text(&self.publisher, cx),
            &text(&self.genres, cx),
        )
    }
}

impl Render for MetadataDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reset = MetadataEdit {
            developer: Some(None),
            publisher: Some(None),
            genres: Some(None),
        };
        let fields = [
            (
                t("library.metadata.developer"),
                Some(("bulk-meta-help", t("library.metadata.help"))),
                &self.developer,
            ),
            (t("library.metadata.publisher"), None, &self.publisher),
            (
                t("library.sideload.field.genres"),
                Some(("bulk-meta-genres", t("library.metadata.genres"))),
                &self.genres,
            ),
        ];
        v_flex()
            .gap_3p5()
            .children(fields.into_iter().map(|(label, tip, input)| {
                field_block(
                    label,
                    tip,
                    capsule_input(input, None, false, true, window, cx).into_any_element(),
                    cx,
                )
            }))
            .child(footer_bar(
                Some(
                    ghost_btn(
                        "metadata-reset",
                        t("library.metadata.reset"),
                        cx.listener(move |this, _, w, cx| this.save(reset.clone(), w, cx)),
                    )
                    .with_icon(IconName::RotateCcw)
                    .with_disabled(self.saving)
                    .into_any_element(),
                ),
                vec![
                    close_modal_button("metadata-cancel", t("library.common.cancel")),
                    primary_btn(
                        "metadata-save",
                        t("library.metadata.save"),
                        cx.listener(|this, _, w, cx| {
                            let edit = this.entered(cx);
                            this.save(edit, w, cx)
                        }),
                    )
                    .with_loading(self.saving)
                    .into_any_element(),
                ],
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(developer: Option<&str>, genres: &[&str]) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            developer: developer.map(str::to_string),
            genres: genres.iter().map(|g| g.to_string()).collect(),
            ..Default::default()
        })
    }

    #[test]
    fn shared_values_show_and_differing_ones_wait_for_typing() {
        let games = [
            game(Some("Supergiant"), &["Action", "Roguelike"]),
            game(Some("Supergiant"), &["Action"]),
        ];
        let before = shared(&games);
        assert_eq!(before.developer.as_deref(), Some("Supergiant"));
        assert_eq!(before.publisher.as_deref(), Some(""));
        assert_eq!(before.genres, None);
        assert!(edit_from(&before, "Supergiant", "", "").is_empty());
        let edit = edit_from(&before, "", "", "Roguelike; Action ,");
        assert_eq!(edit.developer, Some(None));
        assert_eq!(edit.publisher, None);
        assert_eq!(
            edit.genres,
            Some(Some(vec!["Roguelike".to_string(), "Action".to_string()]))
        );
    }
}
