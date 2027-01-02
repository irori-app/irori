//! Per-store activity and paged library covers. Only the current store holds
//! references to games, and only the current page requests textures.

use super::widgets::card_title;
use super::{AccountsView, SourceSelection};
use crate::common::{card, card_grid_capped, card_grid_columns, plain_tooltip};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{GameInfo, Runner};
use irori_services::UserData;
use irori_ui::components::{CapsuleBtn, CapsuleTab, CapsuleTabs, GameCover};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{Route, models, navigate};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Preview {
    pub latest: Option<Session>,
    installed: Vec<Arc<GameInfo>>,
    library: Vec<Arc<GameInfo>>,
}

#[derive(Clone)]
pub(crate) struct Session {
    pub game: Arc<GameInfo>,
    pub timestamp: i64,
    pub minutes: u64,
}

impl SourceSelection {
    fn includes(&self, game: &GameInfo) -> bool {
        match self {
            Self::Store(runner) => game.runner_ref() == runner,
            Self::WineLauncher(kind) => {
                game.runner() == Runner::Launchers
                    && game
                        .app_name
                        .split_once(':')
                        .is_some_and(|(prefix, _)| prefix == kind.id())
            }
            Self::Romm => irori_ui_dialogs::library_model::romm::from_romm(&game.id()),
            // Importers and the Xbox app settings panel do not own store sessions.
            Self::Importer(_) | Self::XboxApp => false,
        }
    }
}

impl Preview {
    fn collect<'a>(
        source: &SourceSelection,
        games: impl Iterator<Item = &'a Arc<GameInfo>>,
        user: &UserData,
        now: i64,
    ) -> Self {
        let mut result = Self::default();
        for game in games.filter(|g| source.includes(g) && !g.store_hidden) {
            let key = game.key_str();
            if user.hidden.contains(key.as_str()) {
                continue;
            }
            if let SourceSelection::Store(runner) = source {
                result.library.push(game.clone());
                if game.is_installed && !runner.is_read_only() {
                    result.installed.push(game.clone());
                }
            }
            let Some(record) = user.playtime.get(key.as_str()) else {
                continue;
            };
            let Some(ts) = record
                .last_played
                .as_deref()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s.trim()).ok())
                .map(|d| d.timestamp())
                .filter(|ts| (1..=now).contains(ts))
            else {
                continue;
            };
            if result.latest.as_ref().is_none_or(|s| ts > s.timestamp) {
                result.latest = Some(Session {
                    game: game.clone(),
                    timestamp: ts,
                    minutes: record.total_minutes,
                });
            }
        }
        if let Some(session) = &result.latest {
            for list in [&mut result.installed, &mut result.library] {
                if let Some(pos) = list.iter().position(|g| Arc::ptr_eq(g, &session.game)) {
                    list[..=pos].rotate_right(1);
                }
            }
        }
        result
    }
}

const MIN_COVER: f32 = 5.3;
const MAX_COVERS: u16 = 12;

pub(super) struct ShelfParts {
    pub show_all: bool,
    pub count: usize,
    pub switcher: Option<AnyElement>,
    pub pager: Option<AnyElement>,
    pub grid: AnyElement,
}

impl AccountsView {
    pub(super) fn sync_preview(&mut self, cx: &mut Context<Self>) {
        self.preview = match &self.selected {
            Some(source) if !matches!(source, SourceSelection::Importer(_)) => {
                let lib = models(cx).library.read(cx);
                Preview::collect(
                    source,
                    lib.snapshot.all_games(),
                    &lib.user,
                    chrono::Utc::now().timestamp(),
                )
            }
            _ => Preview::default(),
        };
        if let Some(SourceSelection::WineLauncher(_)) = self.selected
            && let Some(launchers) = &self.launchers
        {
            launchers.update(cx, |view, cx| {
                view.recent = self.preview.latest.clone();
                cx.notify();
            });
        }
        if self.selected == Some(SourceSelection::Romm)
            || self.romm_detail.read(cx).recent.is_some()
        {
            self.romm_detail.update(cx, |view, cx| {
                view.recent = self
                    .preview
                    .latest
                    .clone()
                    .filter(|_| self.selected == Some(SourceSelection::Romm));
                cx.notify();
            });
        }
        cx.notify();
    }

    pub(super) fn shelf_parts(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<ShelfParts> {
        let installed = &self.preview.installed;
        let library = &self.preview.library;
        let can_switch = !installed.is_empty() && library.len() > installed.len();
        let all = installed.is_empty() || (can_switch && self.show_library);
        let games = if all { library } else { installed };
        if games.is_empty() {
            return None;
        }
        let columns = card_grid_columns(&self.shelf_width, MIN_COVER, MAX_COVERS, window);
        let last = games.len().div_ceil(columns).saturating_sub(1);
        let page = (self.shelf_offset / columns).min(last);
        let start = page * columns;
        let available = self.shelf_width.get() / window.rem_size();
        let width = ((available + 1.) / columns as f32 - 1.).clamp(3.5, 7.75);
        let radius = cx.theme().radius;
        let items = games
            .iter()
            .skip(start)
            .take(columns)
            .map(|game| {
                let id = game.id();
                let title: gpui_kit::SharedString = game.title.clone().into();
                let accent = cx.theme().primary;
                div()
                    .id(ElementId::Name(format!("store-cover-{}", id.key()).into()))
                    .debug_selector(move || {
                        if all {
                            "store-library-cover".into()
                        } else {
                            "store-installed-cover".into()
                        }
                    })
                    .keyboard_focusable(cx)
                    .w(rems(width))
                    .rounded(radius)
                    .overflow_hidden()
                    .cursor_pointer()
                    .border_1()
                    .border_color(cx.theme().border)
                    .hover(move |s| s.border_color(accent))
                    .tooltip(move |window, cx| plain_tooltip(title.clone(), window, cx))
                    .on_click(move |_, _, cx| navigate(Route::Game(id.clone()), cx))
                    .child(
                        GameCover::new(game.clone())
                            .width(rems(width))
                            .radius(radius),
                    )
                    .into_any_element()
            })
            .collect();
        let switcher = can_switch.then(|| {
            CapsuleTabs::new("store-shelf-filter")
                .selected_index(usize::from(all))
                .child(
                    CapsuleTab::new(t("manage.accounts.kpi.installed"))
                        .debug_selector("store-shelf-installed"),
                )
                .child(
                    CapsuleTab::new(t("manage.accounts.library"))
                        .debug_selector("store-shelf-library"),
                )
                .on_click(cx.listener(|this, index: &usize, _, cx| {
                    this.show_library = *index == 1;
                    this.shelf_offset = 0;
                    cx.notify();
                }))
                .into_any_element()
        });
        let pager = (last > 0).then(|| {
            let arrow =
                |name: &'static str, icon, target: usize, tip: gpui_kit::SharedString| CapsuleBtn {
                    icon: Some(icon),
                    debug_id: Some(name.into()),
                    disabled: target == page,
                    tooltip: Some(tip.clone()),
                    a11y_label: Some(format!("{tip} · {} / {}", target + 1, last + 1).into()),
                    on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                        this.shelf_offset = target * columns;
                        cx.notify();
                    }))),
                    ..CapsuleBtn::new(
                        name.into(),
                        irori_ui::components::CapsuleBtnVariant::Outline,
                    )
                };
            h_flex()
                .items_center()
                .gap_2()
                .child(arrow(
                    "stores-covers-prev",
                    IconName::ChevronLeft,
                    page.saturating_sub(1),
                    t("manage.accounts.previous_page"),
                ))
                .child(
                    div()
                        .text_xs()
                        .child(format!("{} / {}", page + 1, last + 1)),
                )
                .child(arrow(
                    "stores-covers-next",
                    IconName::ChevronRight,
                    (page + 1).min(last),
                    t("manage.accounts.next_page"),
                ))
                .into_any_element()
        });
        Some(ShelfParts {
            show_all: all,
            count: games.len(),
            switcher,
            pager,
            grid: card_grid_capped(&self.shelf_width, MIN_COVER, MAX_COVERS, items, window)
                .into_any_element(),
        })
    }

    pub(super) fn shelf_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let parts = self.shelf_parts(window, cx)?;
        let leading = parts.switcher.unwrap_or_else(|| {
            let label = if parts.show_all {
                t("manage.accounts.library")
            } else {
                t("manage.accounts.local_source_title")
            };
            card_title(label, None, cx)
        });
        let row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(leading)
            .children(parts.pager);
        Some(
            card(cx)
                .p_4()
                .child(v_flex().w_full().gap_2().child(row).child(parts.grid))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(runner: Runner, id: &str, installed: bool) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            runner: Some(runner),
            app_name: id.to_string(),
            title: id.to_string(),
            is_installed: installed,
            ..Default::default()
        })
    }

    #[test]
    fn launcher_and_romm_activity_stays_with_its_source() {
        use irori_ui::store_ports::launchers::LauncherKind;
        for kind in LauncherKind::ALL {
            let source = SourceSelection::WineLauncher(kind);
            let name = format!("{}:game", kind.id());
            assert!(source.includes(&game(Runner::Launchers, &name, true)));
            assert!(!source.includes(&game(Runner::Launchers, "xbox:game", true)));
            assert!(!source.includes(&game(Runner::Gog, &name, true)));
        }
        let rom = String::from("romm:1");
        assert!(SourceSelection::Romm.includes(&game(Runner::Emulation, &rom, false)));
        assert!(SourceSelection::Romm.includes(&game(Runner::Sideload, &rom, false)));
        assert!(!SourceSelection::Romm.includes(&game(Runner::Sideload, "added", true)));
        assert!(!SourceSelection::Romm.includes(&game(Runner::Emulation, "local", true)));
        assert!(!SourceSelection::Romm.includes(&game(Runner::Steam, &rom, false)));
    }

    #[test]
    fn sessions_are_per_store_even_when_titles_match_and_games_are_uninstalled() {
        let games = [
            game(Runner::Steam, "shared", true),
            game(Runner::Gog, "shared", true),
            game(Runner::Gog, "latest", false),
            game(Runner::Legendary, "shared", true),
        ];
        let mut user = UserData::default();
        for (game, date) in games.iter().zip([
            "2026-01-04T12:00:00Z",
            "2026-01-03T14:00:00+03:00",
            "2026-01-03T12:00:00Z",
        ]) {
            user.playtime
                .entry(game.id().key())
                .or_default()
                .last_played = Some(date.into());
        }
        let preview = |r| {
            Preview::collect(
                &SourceSelection::Store(r),
                games.iter(),
                &user,
                1_800_000_000,
            )
        };
        let gog = preview(Runner::Gog);
        assert_eq!(
            gog.latest.as_ref().map(|s| s.game.app_name.as_str()),
            Some("latest")
        );
        assert_eq!(gog.installed.len(), 1);
        assert_eq!(
            preview(Runner::Steam).latest.map(|s| s.game.runner()),
            Some(Runner::Steam)
        );
        let epic = preview(Runner::Legendary);
        assert!(epic.latest.is_none());
        assert_eq!(epic.installed.len(), 1);
        let empty = preview(Runner::Xbox);
        assert!(empty.latest.is_none() && empty.installed.is_empty());
    }

    #[test]
    fn hidden_games_and_bad_dates_cannot_be_featured() {
        let mut games = [
            game(Runner::Steam, "hidden", true),
            game(Runner::Steam, "store_hidden", true),
            game(Runner::Steam, "never", true),
            game(Runner::Steam, "future", true),
            game(Runner::Steam, "broken", false),
        ];
        let mut user = UserData::default();
        Arc::make_mut(&mut games[1]).store_hidden = true;
        user.hidden.insert(games[0].id().key());
        for (game, date) in games.iter().zip([
            "2026-01-04T12:00:00Z",
            "2026-01-04T12:00:00Z",
            "1970-01-01T00:00:00Z",
            "2099-01-01T00:00:00Z",
            "invalid",
        ]) {
            user.playtime
                .entry(game.id().key())
                .or_default()
                .last_played = Some(date.into());
        }
        let preview = Preview::collect(
            &SourceSelection::Store(Runner::Steam),
            games.iter(),
            &user,
            1_800_000_000,
        );
        assert!(preview.latest.is_none());
        assert_eq!(preview.installed.len(), 2);
        assert_eq!(preview.library.len(), 3);
    }
}
