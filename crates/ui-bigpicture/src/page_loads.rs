//! Page-owned, demand-driven reads. A token distinguishes two visits to the
//! same game, even when both use the same language and catalog revision.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Context, Task};
use irori_core::{GameId, Runner};
use irori_ui::models;

use crate::session::{HeroTab, HeroZone, PageView};
use crate::types::OptionsTab;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Summary,
    Details,
    Related,
    News,
    Achievements,
    Backups,
    Wine,
    Controller,
    Tracks,
}

impl Section {
    pub fn visible(
        view: PageView,
        hero_tab: HeroTab,
        tab: OptionsTab,
        zone: HeroZone,
        expanded: bool,
    ) -> Option<Self> {
        match view {
            PageView::Hero if hero_tab == HeroTab::News => Some(Self::News),
            PageView::Hero if hero_tab == HeroTab::Achievements => Some(Self::Achievements),
            PageView::Hero if hero_tab == HeroTab::Details => Some(Self::Details),
            PageView::Options => match tab {
                OptionsTab::Saves => Some(Self::Backups),
                OptionsTab::Compatibility => Some(Self::Wine),
                OptionsTab::Controller => Some(Self::Controller),
                OptionsTab::Manage => Some(Self::Tracks),
                _ => None,
            },
            PageView::Hero if zone == HeroZone::Related => Some(Self::Related),
            PageView::Hero if expanded || zone == HeroZone::About => Some(Self::Details),
            PageView::Hero => None,
        }
    }

    /// Some operations can persist a shared index. Drop only this consumer
    /// while allowing those operations to finish their atomic write.
    fn exclusive(self) -> bool {
        matches!(
            self,
            Self::Tracks
                | Self::Controller
                | Self::Related
                | Self::Wine
                | Self::Backups
                | Self::News
                | Self::Details
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    Failed,
}

#[derive(PartialEq, Eq)]
struct Profile {
    game: GameId,
    language: String,
    account: Option<String>,
    owners: Vec<String>,
    news: bool,
    file_achievements: bool,
}

impl Profile {
    fn read(id: &GameId, cx: &App) -> Self {
        let m = models(cx);
        let app = &m.settings.read(cx).app;
        Self {
            game: id.clone(),
            language: app.ui_language.clone(),
            account: app
                .game_accounts
                .get(&id.key())
                .or_else(|| app.store_default_accounts.get(id.runner.id()))
                .cloned(),
            owners: m
                .library
                .read(cx)
                .snapshot
                .owners
                .get(id)
                .cloned()
                .unwrap_or_default(),
            news: app.news,
            file_achievements: app.file_achievements,
        }
    }
}

/// The existence of a card must never depend on having fetched its full list.
pub fn achievement_source(id: &GameId, files_enabled: bool) -> bool {
    matches!(
        id.runner,
        Runner::Legendary
            | Runner::Steam
            | Runner::Gog
            | Runner::Emulation
            | Runner::Launchers
            | Runner::Recomp
            | Runner::GameJolt
            | Runner::Xbox
            | Runner::Extension(_)
    ) || (files_enabled && id.runner == Runner::Sideload)
}

pub struct Ticket {
    section: Section,
    token: Arc<()>,
}

struct Slot {
    token: Arc<()>,
    revision: u64,
    status: Status,
    task: Option<Task<()>>,
}

pub struct Loads {
    profile: Profile,
    slots: HashMap<Section, Slot>,
    pub expanded: bool,
    visit: Arc<()>,
}

impl Loads {
    pub fn new(id: &GameId, cx: &App) -> Self {
        Self {
            profile: Profile::read(id, cx),
            slots: HashMap::new(),
            expanded: false,
            visit: Arc::new(()),
        }
    }

    pub fn visit(&self) -> Arc<()> {
        self.visit.clone()
    }

    pub fn same_visit(&self, visit: &Arc<()>) -> bool {
        Arc::ptr_eq(&self.visit, visit)
    }

    pub fn current(&self, cx: &App) -> bool {
        self.profile == Profile::read(&self.profile.game, cx)
    }

    /// Dropping the GPUI task also drops any exclusive abort-on-drop read.
    /// Reopening a completed section can reuse the value in the page model.
    pub fn select(&mut self, section: Option<Section>) {
        self.slots.retain(|k, slot| {
            *k == Section::Summary
                || slot.status == Status::Ready
                || Some(*k) == section
                || (*k == Section::Details && section == Some(Section::Related))
        });
    }

    pub fn status(&self, section: Section) -> Option<Status> {
        self.slots.get(&section).map(|slot| slot.status)
    }

    pub fn invalidate(&mut self, section: Section) {
        self.slots.remove(&section);
    }

    pub fn begin(&mut self, section: Section, revision: u64) -> Option<Ticket> {
        if self
            .slots
            .get(&section)
            .is_some_and(|slot| slot.revision == revision)
        {
            return None;
        }
        let token = Arc::new(());
        self.slots.insert(
            section,
            Slot {
                token: token.clone(),
                revision,
                status: Status::Loading,
                task: None,
            },
        );
        Some(Ticket { section, token })
    }

    pub fn attach(&mut self, section: Section, task: Task<()>) {
        if let Some(slot) = self.slots.get_mut(&section) {
            slot.task = Some(task);
        }
    }

    fn accept(&mut self, ticket: &Ticket, succeeded: bool) -> bool {
        let Some(slot) = self.slots.get_mut(&ticket.section) else {
            return false;
        };
        if !Arc::ptr_eq(&slot.token, &ticket.token) || slot.status != Status::Loading {
            return false;
        }
        slot.status = if succeeded {
            Status::Ready
        } else {
            Status::Failed
        };
        true
    }

    pub fn fetch<V: 'static, T: Send + 'static>(
        ticket: Ticket,
        work: impl Future<Output = anyhow::Result<T>> + Send + 'static,
        owner: fn(&mut V) -> Option<&mut Self>,
        apply: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
        cx: &mut Context<V>,
    ) -> Task<()> {
        irori_core::activity_metrics::count(|m| &m.sections);
        let task = irori_ui::run(cx, work);
        let exclusive = ticket.section.exclusive();
        // Wrap before the first poll so even an immediately closed page cancels.
        let (shared, exclusive) = if exclusive {
            (None, Some(task.abort_on_drop()))
        } else {
            (Some(task), None)
        };
        cx.spawn(async move |this, cx| {
            let result = match (shared, exclusive) {
                (Some(task), _) => task.await,
                (_, Some(task)) => task.await,
                _ => return,
            };
            this.update(cx, |view, cx| {
                if !owner(view).is_some_and(|s| s.current(cx) && s.accept(&ticket, result.is_ok()))
                {
                    irori_core::activity_metrics::count(|m| &m.discarded);
                    return;
                }
                match result {
                    Ok(value) => apply(view, value, cx),
                    Err(error) => {
                        tracing::debug!(?ticket.section, %error, "game section unavailable")
                    }
                }
                cx.notify();
            })
            .ok();
        })
    }
}

/// Retry is available through the same controller action as the on-screen glyph.
pub fn hint<V: 'static>(
    status: Status,
    c: crate::Colors,
    retry: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> Option<gpui_kit::AnyElement> {
    use crate::glyphs::{active_kind, glyph};
    use gpui_kit::{
        InteractiveElement as _, IntoElement as _, ParentElement as _,
        StatefulInteractiveElement as _, Styled as _, component::h_flex,
    };
    use irori_ui::{gamepad::GamepadInput, i18n::t};
    let row = h_flex()
        .w_full()
        .justify_center()
        .gap_2()
        .py_1()
        .text_sm()
        .text_color(c.muted_foreground);
    match status {
        Status::Ready => None,
        Status::Loading => Some(
            row.child(t("bigpicture.overlay.drawer.loading"))
                .into_any_element(),
        ),
        Status::Failed => Some(
            row.id("bp-retry-section")
                .cursor_pointer()
                .child(t("bigpicture.page.section_failed"))
                .child(glyph(GamepadInput::Alt, active_kind(cx), c, cx))
                .child(t("ui.notify.action_retry"))
                .on_click(cx.listener(move |this, _, _, cx| retry(this, cx)))
                .into_any_element(),
        ),
    }
}

#[cfg(test)]
#[path = "page_loads_tests.rs"]
mod tests;
