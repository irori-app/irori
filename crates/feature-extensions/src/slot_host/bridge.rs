//! A native, read-only exchange. No paths, results or events go to the extension.
//! Importing never changes store records. The comparison lives only in this view.
use super::*;
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{PathPromptOptions, component::h_flex, div};
use irori_extensions::dx::snapshot::{
    MAX_BYTES, MAX_GAMES, MAX_SESSIONS, read_file, save_file, validate,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _};
use std::collections::HashMap;
use std::path::Path;
const PAGE: usize = 8;
#[derive(Default)]
pub(super) struct Transfer {
    current: Option<Preview>,
    review: Option<(bool, Preview)>,
    page: usize,
    busy: bool,
}
struct Preview {
    file: Value,
    local: Option<HashMap<String, [u64; 4]>>,
}

fn totals(game: &Value) -> [u64; 4] {
    [
        game["minutes"].as_u64().unwrap_or_default(),
        game["unlocked"].as_u64().unwrap_or_default(),
        game["total"].as_u64().unwrap_or_default(),
        game["sessions"].as_array().map_or(0, Vec::len) as u64,
    ]
}

fn compare_counts(game: &Value, local: Option<&HashMap<String, [u64; 4]>>) -> [String; 3] {
    let source = local.and_then(|m| m.get(game["key"].as_str()?));
    let from = |idx: usize| source.map_or_else(|| "∅".to_owned(), |v| v[idx].to_string());
    let [mins, done, total, history] = totals(game);
    if local.is_some() {
        let achievements = source.map_or_else(|| "∅".to_owned(), |v| format!("{}/{}", v[1], v[2]));
        [
            format!("{} → {mins}", from(0)),
            format!("{achievements} → {done}/{total}"),
            format!("{} → {history}", from(3)),
        ]
    } else {
        [
            mins.to_string(),
            format!("{done}/{total}"),
            history.to_string(),
        ]
    }
}

fn capture(b: &irori_services::Backend) -> Result<Value> {
    let library = b.library();
    let user = b.userdata.snapshot();
    let achievements = b.cached_achievement_index();
    let mut history = HashMap::<String, Vec<Value>>::new();
    for (i, s) in b.visible_sessions().into_iter().enumerate() {
        ensure!(i < MAX_SESSIONS, "history exceeds the session limit");
        if !user.hidden.contains(&s.game) {
            history
                .entry(s.game)
                .or_default()
                .push(serde_json::json!([s.started, s.seconds]));
        }
    }
    let mut rows = Vec::new();
    for g in &library.games {
        let key = g.id().key();
        if g.store_hidden || user.hidden.contains(&key) {
            continue;
        }
        ensure!(rows.len() < MAX_GAMES, "library exceeds the game limit");
        let a = achievements.games.get(&key);
        rows.push(serde_json::json!({"key":key,"title":g.title,
            "minutes":user.playtime.get(&key).map_or(0,|p|p.total_minutes),
            "unlocked":a.map_or(0,|v|v.unlocked),"total":a.map_or(0,|v|v.total),
            "sessions":history.remove(&key).unwrap_or_default()}));
    }
    let value = serde_json::json!({"irori_library":1,"games":rows});
    validate(&value)?;
    ensure!(
        serde_json::to_vec(&value)?.len() <= MAX_BYTES,
        "snapshot exceeds 8 MiB"
    );
    Ok(value)
}

impl Transfer {
    fn start_snapshot(&mut self, export: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || irori_ui::models::viewer_mode(cx) {
            return;
        }
        self.busy = true;
        self.page = 0;
        cx.notify();
        let pick = (!export).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(t("addons.label.import")),
            })
        });
        let b = backend(cx);
        cx.spawn_in(w, async move |this, cx| {
            let file = if let Some(rx) = pick {
                rx.await
                    .ok()
                    .and_then(Result::ok)
                    .flatten()
                    .and_then(|paths| paths.into_iter().next())
            } else {
                None
            };
            let read = b.clone();
            let result = b
                .spawn_blocking(move || match file {
                    Some(file) => {
                        let file = read_file(&file)?;
                        let current = capture(&read)?;
                        let local = current["games"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|game| {
                                Some((game["key"].as_str()?.to_owned(), totals(game)))
                            })
                            .collect();
                        Ok::<_, anyhow::Error>(Some(Preview {
                            file,
                            local: Some(local),
                        }))
                    }
                    None if export => {
                        capture(&read).map(|file| Some(Preview { file, local: None }))
                    }
                    None => Ok(None),
                })
                .await
                .context("snapshot task")
                .and_then(|r| r);
            if let Err(e) = this.update_in(cx, move |s, w, cx| {
                s.busy = false;
                if !irori_ui::models::viewer_mode(cx) {
                    match result {
                        Ok(value) => s.review = value.map(|v| (export, v)),
                        Err(e) => {
                            toast::notify_error(t("settings.addons.workshop.review"), &e, w, cx)
                        }
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("snapshot closed: {e:#}");
            }
        })
        .detach();
    }

    fn confirm_snapshot(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || irori_ui::models::viewer_mode(cx) {
            return;
        }
        let Some((export, data)) = self.review.take() else {
            return;
        };
        self.page = 0;
        cx.notify();
        if !export {
            self.current = Some(data);
            return;
        }
        let rx = cx.prompt_for_new_path(Path::new("."), Some("Irori-library.json"));
        let b = backend(cx);
        self.busy = true;
        cx.spawn_in(w, async move |this, cx| {
            let result = if let Ok(Ok(Some(path))) = rx.await {
                b.spawn_blocking(move || save_file(&path, &data.file))
                    .await
                    .context("snapshot task")
                    .and_then(|r| r)
                    .map(|()| true)
            } else {
                Ok(false)
            };
            if let Err(e) = this.update_in(cx, move |s, w, cx| {
                s.busy = false;
                match result {
                    Ok(true) => toast::notify_success(t("addons.label.export"), w, cx),
                    Err(e) => toast::notify_error(t("addons.label.export"), &e, w, cx),
                    _ => {}
                }
                cx.notify();
            }) {
                tracing::debug!("snapshot closed: {e:#}");
            }
        })
        .detach();
    }
}
impl Render for Transfer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_2().w_full();
        if self.busy {
            return body.child(t("shell.addons.slot.loading"));
        }
        let mut row = h_flex().gap_2().flex_wrap();
        if let Some((export, _)) = &self.review {
            row = row
                .child(
                    CapsuleBtn::primary(
                        "snapshot-confirm",
                        t(if *export {
                            "addons.label.export"
                        } else {
                            "addons.label.import"
                        }),
                    )
                    .on_press(cx.listener(|s, _, w, cx| s.confirm_snapshot(w, cx))),
                )
                .child(
                    CapsuleBtn::outline("snapshot-cancel", t("settings.addons.action.cancel"))
                        .on_press(cx.listener(|s, _, _, cx| {
                            s.review = None;
                            s.page = 0;
                            cx.notify();
                        })),
                );
            body = body.child(t("settings.addons.workshop.snapshot"));
        } else {
            row = row
                .child(
                    CapsuleBtn::outline("snapshot-import", t("addons.label.import"))
                        .on_press(cx.listener(|s, _, w, cx| s.start_snapshot(false, w, cx))),
                )
                .child(
                    CapsuleBtn::outline("snapshot-export", t("addons.label.export"))
                        .on_press(cx.listener(|s, _, w, cx| s.start_snapshot(true, w, cx))),
                );
            if self.current.is_some() {
                row = row.child(
                    CapsuleBtn::ghost("snapshot-close", t("settings.addons.action.close"))
                        .on_press(cx.listener(|s, _, _, cx| {
                            s.current = None;
                            s.page = 0;
                            cx.notify();
                        })),
                );
            }
        }
        if let Some(data) = self
            .review
            .as_ref()
            .map(|(_, d)| d)
            .or(self.current.as_ref())
            && let Some(games) = data.file["games"].as_array()
        {
            let heading = if data.local.is_some() {
                format!(
                    "{} → {} · {}",
                    t("shell.nav.library"),
                    t("addons.label.import"),
                    games.len()
                )
            } else {
                format!("{} · {}", t("shell.nav.library"), games.len())
            };
            body = body
                .child(div().text_sm().child(heading))
                .child(desktop::table_line(
                    &[
                        t("manage.addons.catalog.sort_name").to_string(),
                        t("settings.addons.workshop.minutes").to_string(),
                        t("settings.addons.workshop.achievements").to_string(),
                        t("settings.addons.workshop.sessions").to_string(),
                    ],
                    true,
                    cx,
                ));
            for game in games.iter().skip(self.page * PAGE).take(PAGE) {
                let [mins, achievements, sessions] = compare_counts(game, data.local.as_ref());
                body = body.child(desktop::table_line(
                    &[
                        game["title"].as_str().unwrap_or_default().into(),
                        mins,
                        achievements,
                        sessions,
                    ],
                    false,
                    cx,
                ));
            }
            let pages = games.len().div_ceil(PAGE);
            if pages > 1 {
                row = row
                    .child(
                        CapsuleBtn::ghost("snapshot-prev", "‹".into())
                            .off(self.page == 0)
                            .on_press(cx.listener(|s, _, _, cx| {
                                s.page = s.page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(format!("{} / {pages}", self.page + 1))
                    .child(
                        CapsuleBtn::ghost("snapshot-next", "›".into())
                            .off(self.page + 1 >= pages)
                            .on_press(cx.listener(move |s, _, _, cx| {
                                s.page = (s.page + 1).min(pages - 1);
                                cx.notify();
                            })),
                    );
            }
        }
        body.child(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_matches_stable_ids_and_distinguishes_missing_games() {
        let game = serde_json::json!({"key":"a:3","title":"Demo","minutes":15,"total":2,"unlocked":1,"sessions":[["2026-05-21",900]]});
        let mut local = HashMap::from([("b:3".into(), [1, 0, 2, 1])]);
        assert_eq!(compare_counts(&game, None), ["15", "1/2", "1"]);
        assert_eq!(compare_counts(&game, Some(&local))[0], "∅ → 15");
        local.insert("a:3".into(), [10, 0, 2, 0]);
        assert_eq!(
            compare_counts(&game, Some(&local)),
            ["10 → 15", "0/2 → 1/2", "0 → 1"]
        );
    }
}
