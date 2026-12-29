//! Coalesce rebuilds using a single notification. Never park a previous
//! library snapshot, busy flag, or network permit behind a game session.

use crate::Backend;

impl Backend {
    pub(crate) fn spawn_library_maintenance(&self) {
        let b = self.clone();
        self.spawn(async move {
            let mut completed = None;
            loop {
                b.library_maintenance.notified().await;
                b.activity.wait_maintenance().await;
                let Some(ticket) = b.activity.speculate() else {
                    b.library_maintenance.notify_one();
                    continue;
                };
                let snapshot = b.library();
                let key = (snapshot.revision, b.is_online());
                if completed == Some(key) {
                    continue;
                }
                if b.settings.app().ui.program_icon_art {
                    let worker = b.clone();
                    let snap = snapshot.clone();
                    let budget = ticket.clone();
                    let icons = b.spawn_blocking(move || {
                        budget.valid()
                            && worker
                                .program_icons
                                .refresh(snap.games_with_copies().as_ref())
                    });
                    if matches!(icons.await, Ok(true)) {
                        b.rebuild_library();
                    }
                }
                if !b.isolated && b.is_online() && ticket.valid() {
                    let games = snapshot.games_with_copies();
                    let list = games.as_ref();
                    let apps: Vec<u32> = list
                        .iter()
                        .filter_map(|g| b.steam_links.linked(g).app_id())
                        .collect();
                    let language = irori_steam_api::achievements::steam_language(
                        &b.settings.app().ui_language,
                    );
                    let allow = || ticket.valid() && b.is_online();
                    irori_core::activity_metrics::mark("library_maintenance");
                    let (facts, tags) = tokio::join!(
                        b.facts.refresh_with(
                            list,
                            allow,
                            |g| b.steam_links.linked(g).app_id(),
                            || b.rebuild_library()
                        ),
                        b.steam_tags.refresh(&apps, language, allow),
                    );
                    if facts || tags {
                        b.rebuild_library();
                    }
                    if allow() && b.match_steam_titles(list, &ticket).await {
                        b.rebuild_library();
                    }
                }
                if ticket.valid() {
                    completed = Some(key);
                } else {
                    b.library_maintenance.notify_one();
                }
            }
        });
    }
}
