//! The details panel beside the page's content: who made the game, how much
//! it was played, where it is installed and how long it takes to beat, as a
//! table of label and value rows.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, Styled, div, px, relative,
};
use irori_core::util::{format_bytes, unix_now};
use irori_core::{Event, GameInfo, GameMode, Runner};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::GamePage;
use crate::detail_rows::DetailRow;
use crate::i18n::platform_label;
use crate::load::{calendar_date, format_day, parse_date};
use crate::ops;
use crate::saves::CloudSupport;

/// Share of a row's width its label takes; labels wrap within it.
const LABEL_SHARE: f32 = 0.38;

/// A label and value row of the table.
fn row(label: impl Into<SharedString>, value: impl IntoElement, muted: Hsla) -> AnyElement {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .py_1p5()
        .text_sm()
        .child(
            div()
                .w(relative(LABEL_SHARE))
                .flex_shrink_0()
                .text_color(muted)
                .child(label.into()),
        )
        .child(div().flex_1().min_w_0().child(value))
        .into_any_element()
}

/// A plain text value, cut short when it doesn't fit.
fn text(value: impl Into<SharedString>) -> AnyElement {
    div().truncate().child(value.into()).into_any_element()
}

/// Chips shown before the rest collapse into a "+N" chip.
const MAX_CHIPS: usize = 3;

/// `values` as chips, the ones past [`MAX_CHIPS`] counted in a last "+N".
/// A chip never grows past the row: a long name (a developer's, at a large
/// text size) wraps inside it.
fn chips(values: Vec<String>) -> AnyElement {
    let (shown, more) = chip_split(values.len(), MAX_CHIPS);
    h_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .flex_wrap()
        .children(values.into_iter().take(shown).map(|v| {
            Tag::secondary()
                .xsmall()
                .max_w_full()
                .min_w_0()
                .child(div().min_w_0().child(v))
        }))
        .when_some(more, |r, n| {
            r.child(
                Tag::secondary()
                    .xsmall()
                    .child(t_args("game.details.more", &[("count", &n.to_string())])),
            )
        })
        .into_any_element()
}

/// How many of `count` chips to show when at most `max` fit, and how many the
/// "+N" chip stands for. A lone extra shows itself rather than "+1".
fn chip_split(count: usize, max: usize) -> (usize, Option<usize>) {
    if count <= max + 1 {
        (count, None)
    } else {
        (max, Some(count - max))
    }
}

/// Steam tags shown as chips before the rest wait behind "+N".
const TAG_CHIPS: usize = 6;

/// The Steam tags worth a chip: those that no genre or game mode the page
/// already shows names (in the interface language or as Steam spells the
/// mode in English).
pub(super) fn tag_chips(tags: &[String], genres: &[String], modes: &[GameMode]) -> Vec<String> {
    use irori_services::search::tag_key;
    let shown: std::collections::HashSet<String> = genres
        .iter()
        .map(|g| tag_key(g))
        .chain(
            modes
                .iter()
                .map(|m| tag_key(&irori_ui::game_mode::label(*m))),
        )
        .collect();
    tags.iter()
        .filter(|tag| !shown.contains(&tag_key(tag)))
        .filter(|tag| {
            GameMode::from_search(tag).is_none_or(|named| !named.iter().all(|m| modes.contains(m)))
        })
        .cloned()
        .collect()
}

/// The pages the Links row offers besides the store page and the user's
/// own, as name and address: SteamDB for a game with a Steam app, then the
/// pages the compatibility sources found.
pub(super) fn known_links(
    steam_app: Option<u32>,
    compat: Option<&crate::hooks::CompatibilityInfo>,
) -> Vec<(String, String)> {
    let mut links = Vec::new();
    if let Some(app) = steam_app {
        links.push(("SteamDB".into(), format!("https://steamdb.info/app/{app}/")));
    }
    let Some(info) = compat else {
        return links;
    };
    if let Some(url) = &info.pcgamingwiki_url {
        links.push(("PCGamingWiki".into(), url.clone()));
    }
    // A search page isn't the game's.
    if let Some(url) = info.protondb_url.as_ref().filter(|u| u.contains("/app/")) {
        links.push(("ProtonDB".into(), url.clone()));
    }
    if let Some(url) = info
        .scores
        .iter()
        .find(|s| s.source == "IGDB")
        .and_then(|s| s.url.clone())
    {
        links.push(("IGDB".into(), url));
    }
    if let Some(url) = info.how_long_to_beat.as_ref().and_then(|h| h.url.clone()) {
        links.push(("HowLongToBeat".into(), url));
    }
    links
}

/// The install's size as the store gives it, else as measured on disk
/// (marked as such), else nothing.
pub(super) fn install_size_text(
    store_bytes: u64,
    store_text: &str,
    measured: Option<u64>,
) -> String {
    if store_bytes > 0 {
        return format_bytes(store_bytes);
    }
    if !store_text.trim().is_empty() {
        return store_text.to_string();
    }
    match measured.filter(|b| *b > 0) {
        Some(bytes) => t_args(
            "game.details.measured_size",
            &[("size", &format_bytes(bytes))],
        )
        .to_string(),
        None => String::new(),
    }
}

/// Shorten an install path to `…/parent/leaf` for narrow inspector rows.
pub(super) fn shorten_install_path(path: &std::path::Path) -> String {
    let parts: Vec<_> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy()),
            _ => None,
        })
        .collect();
    match parts.as_slice() {
        [.., parent, leaf] if parts.len() > 2 => format!("…/{parent}/{leaf}"),
        _ => path.display().to_string(),
    }
}

/// Rows separated into groups by a hairline.
fn group(rows: Vec<AnyElement>, cx: &App) -> Option<AnyElement> {
    (!rows.is_empty()).then(|| {
        v_flex()
            .w_full()
            .py_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .children(rows)
            .into_any_element()
    })
}

impl GamePage {
    /// Capsule dropdown to switch which signed-in account runs or installs this
    /// game. Returns `None` when fewer than two signed-in accounts apply, so
    /// single-account games stay completely uncluttered.
    pub(super) fn render_account_switcher_pill(
        &self,
        game: &GameInfo,
        id: &'static str,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !(self.id.runner.manages_installs() || self.id.runner == Runner::Steam) {
            return None;
        }
        let store = backend(cx).store(self.id.runner)?;
        let acc = store.game_account(&self.id.app_name)?;
        self.build_account_switcher_button(game, &store, &acc, id, compact, cx)
    }

    fn build_account_switcher_button(
        &self,
        game: &GameInfo,
        store: &irori_core::DynStore,
        acc: &irori_core::UserInfo,
        id: &'static str,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let can_switch = self.id.runner == Runner::Steam || !game.is_installed;
        let owners = store.game_owners();
        let owner_ids = owners.get(self.id.app_name.as_ref());
        let signed_in: Vec<irori_core::StoreAccount> = store
            .accounts()
            .into_iter()
            .filter(|a| a.signed_in)
            .collect();
        let choices: Vec<irori_core::StoreAccount> = match owner_ids {
            Some(ids) if !ids.is_empty() => signed_in
                .into_iter()
                .filter(|a| ids.iter().any(|id| id == &a.account_id))
                .collect(),
            _ if self.id.runner == Runner::Steam => signed_in,
            _ => Vec::new(),
        };
        if !can_switch || choices.len() < 2 {
            return None;
        }
        let game_key = self.id.key();
        let runner = self.id.runner;
        let current_override = models(cx)
            .settings
            .read(cx)
            .app
            .game_accounts
            .get(&game_key)
            .cloned();
        let label = if acc.display_name.trim().is_empty() {
            acc.account_id.clone()
        } else {
            acc.display_name.clone()
        };
        let btn = Button::new(id)
            .debug_selector(move || id.into())
            .outline()
            .rounded(px(999.))
            .when(compact, |b| b.xsmall().icon(IconName::ChevronDown))
            .when(!compact, |b| b.small().icon(IconName::CircleUser))
            .label(label)
            .tooltip(t("game.info.account"))
            .dropdown_menu(move |menu, _, _| {
                let key_auto = game_key.clone();
                let mut menu = menu
                    .item(
                        PopupMenuItem::new(t("game.info.account_auto"))
                            .checked(current_override.is_none())
                            .on_click(move |_, _, cx| {
                                let b = backend(cx);
                                let key = key_auto.clone();
                                b.settings.update_app(move |s| {
                                    s.game_accounts.remove(&key);
                                });
                                b.bus.emit(Event::LibraryChanged(runner));
                            }),
                    )
                    .separator();
                for choice in &choices {
                    let display = if choice.display_name.trim().is_empty() {
                        choice.account_id.clone()
                    } else {
                        choice.display_name.clone()
                    };
                    let checked = current_override.as_deref() == Some(choice.account_id.as_str());
                    let key_set = game_key.clone();
                    let account_id = choice.account_id.clone();
                    menu = menu.item(PopupMenuItem::new(display).checked(checked).on_click(
                        move |_, _, cx| {
                            let b = backend(cx);
                            let key = key_set.clone();
                            let id = account_id.clone();
                            b.settings.update_app(move |s| {
                                s.game_accounts.insert(key, id);
                            });
                            b.bus.emit(Event::LibraryChanged(runner));
                        },
                    ));
                }
                menu
            });
        Some(btn.into_any_element())
    }

    /// Account row value: plain text when only one account applies, or a
    /// compact capsule dropdown when multiple signed-in accounts can run/install the game.
    fn render_account_value(
        &self,
        game: &GameInfo,
        store: &irori_core::DynStore,
        acc: &irori_core::UserInfo,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.build_account_switcher_button(game, store, acc, "game-account-picker", true, cx)
            .unwrap_or_else(|| text(acc.display_name.clone()))
    }

    /// Size badge for an installed game, or "Not installed".
    pub(super) fn install_size_badge(&self, game: &GameInfo) -> Option<SharedString> {
        let Some(i) = game.install.as_ref().filter(|_| game.is_installed) else {
            return (!game.is_installed).then(|| t("game.hero.not_installed"));
        };
        let s = install_size_text(i.install_size_bytes, &i.install_size, self.measured_size);
        (!s.is_empty()).then(|| SharedString::from(s))
    }

    /// Inspector Card 1: Installation & setup (size badge, shortened location,
    /// build/runtime rows, integrated sandbox card, and bordered `SetupCard`).
    pub(super) fn render_install_setup_card(
        &self,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, hidden) = (self.ink.panel_muted, crate::detail_rows::hidden(cx));
        let shows = |row: DetailRow| row.shown_in(&hidden);
        let mut rows = self.install_rows(game, muted, &shows, cx);
        if (self.id.runner.manages_installs() || self.id.runner == Runner::Steam)
            && shows(DetailRow::Account)
            && let Some(store) = backend(cx).store(self.id.runner)
            && let Some(acc) = store.game_account(&self.id.app_name)
        {
            let value = self.render_account_value(game, &store, &acc, cx);
            rows.push(row(t("game.info.account"), value, muted));
        }
        let (a, b) = ("game.inspector.install_setup", "game.inspector.setup");
        let k = if game.is_installed { a } else { b };
        let ttl = div()
            .min_w_0()
            .child(super::section_title(t(k), self.ink.text));
        let mut head = h_flex().w_full().items_center().justify_between();
        head = head.gap_2().child(ttl);
        if let Some(b) = self.install_size_badge(game) {
            head = head.child(Tag::secondary().xsmall().child(b));
        }
        let mut card = super::panel(self.ink.panel, cx).p_4().gap_3().child(head);
        if !rows.is_empty() {
            card = card.child(v_flex().w_full().children(rows));
        }
        card = card.children(self.render_sandbox(cx));
        card = card.children(game.is_installed.then(|| self.setup.clone()).flatten());
        let mut card = card.id("game-install-setup");
        card = card.debug_selector(|| "game-install-setup".into());
        card.into_any_element()
    }

    /// Inspector Card 2: Deduplicated Details (developer, publisher, game modes,
    /// tags, play dates, reception, inline age rating, and Links with header Edit).
    pub(super) fn render_details_panel(
        &self,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, hidden) = (self.ink.panel_muted, crate::detail_rows::hidden(cx));
        let shows = |row: DetailRow| row.shown_in(&hidden);
        let mut credits = self.credit_rows(game, muted, &shows);
        if let Some(modes) = self.render_game_modes_inline(game, cx) {
            credits.push(row(irori_ui::game_mode::title(), modes, muted));
        }
        let mut tags = Vec::new();
        if !game.tags.is_empty() && shows(DetailRow::Tags) {
            tags.push(row(t("game.details.tags"), chips(game.tags.clone()), muted));
        }
        if shows(DetailRow::SteamTags) {
            tags.extend(self.steam_tag_rows(game, muted, cx));
        }
        let play = self.play_rows(muted, &shows, cx);
        let mut steam = Vec::new();
        if shows(DetailRow::Steam) {
            steam.extend(self.steam_rows(muted));
        }
        if shows(DetailRow::SteamReception) {
            steam.extend(self.reception_rows(&|l, v, m| row(l, v, m), muted));
        }
        if let Some(age) = self.render_age_rating_inline(game, cx) {
            steam.push(row(t("game.age_rating.title"), age, muted));
        }
        let links = shows(DetailRow::Links).then(|| self.render_links_block(game, muted, cx));
        let mut edit = Button::new("details-edit-rows").ghost().xsmall();
        edit = edit
            .icon(IconName::Settings2)
            .tooltip(t("game.details.edit_rows"));
        edit = edit.on_click(|_, w, cx| crate::detail_rows::open_detail_rows_dialog(w, cx));
        let ttl = super::section_title(t("game.info.details"), self.ink.text);
        let mut head = h_flex().w_full().pb_2().gap_2().justify_between();
        head = head.child(div().min_w_0().child(ttl)).child(edit);
        let mut card = super::panel(self.ink.panel, cx).px_4().py_3().child(head);
        card = card.children(group(credits, cx)).children(group(tags, cx));
        card = card.children(group(play, cx)).children(group(steam, cx));
        card.children(links).id("game-details").into_any_element()
    }

    /// The Steam app a game of another store is linked to, with "Link to
    /// Steam" to change it.
    fn steam_rows(&self, muted: Hsla) -> Vec<AnyElement> {
        if matches!(
            self.id.runner,
            irori_core::Runner::Steam | irori_core::Runner::Emulation
        ) {
            return Vec::new();
        }
        let link = self.steam_link;
        let value: AnyElement = match link.app_id() {
            Some(app) => {
                let label = t_args("game.steam_link.app", &[("id", &app.to_string())]);
                match irori_ui::web_url(&format!("https://store.steampowered.com/app/{app}/")) {
                    Some(url) => gpui_kit::component::link::Link::new("details-steam-app")
                        .href(url)
                        .child(label)
                        .into_any_element(),
                    None => text(label),
                }
            }
            None if link == irori_services::SteamLink::NoneChosen => {
                text(t("game.steam_link.none"))
            }
            None => text(t("game.steam_link.not_linked")),
        };
        let id = self.id.clone();
        let change = Button::new("details-steam-link")
            .ghost()
            .xsmall()
            .label(if link.app_id().is_some() {
                t("game.steam_link.change")
            } else {
                t("game.steam_link.link")
            })
            .tooltip(crate::steam_match::describe(link))
            .on_click(move |_, window, cx| {
                crate::steam_match::open_steam_link_dialog(id.clone(), window, cx)
            });
        vec![row(
            "Steam",
            h_flex()
                .w_full()
                .gap_2()
                .justify_between()
                .child(div().min_w_0().truncate().child(value))
                .child(change),
            muted,
        )]
    }

    /// Developer, publisher and release date.
    fn credit_rows(
        &self,
        game: &GameInfo,
        muted: Hsla,
        shows: &dyn Fn(DetailRow) -> bool,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if let Some(d) = game
            .developer
            .as_ref()
            .filter(|d| !d.is_empty() && shows(DetailRow::Developer))
        {
            rows.push(row(
                t("game.details.developer"),
                chips(vec![d.clone()]),
                muted,
            ));
        } else if let Some(names) = self
            .extra
            .ready()
            .map(|e| e.developers.clone())
            .filter(|d| !d.is_empty())
        {
            // A source that filled the page's gaps (VNDB) named them.
            rows.push(row(t("game.details.developer"), chips(names), muted));
        }
        if let Some(p) = game.publisher.as_ref().filter(|p| {
            !p.is_empty() && game.developer.as_ref() != Some(p) && shows(DetailRow::Publisher)
        }) {
            rows.push(row(
                t("game.details.publisher"),
                chips(vec![p.clone()]),
                muted,
            ));
        }
        rows
    }

    /// The game's Steam tags as chips, each showing the library's games with
    /// that tag; the strongest first, the rest behind "+N".
    fn steam_tag_rows(&self, game: &GameInfo, muted: Hsla, cx: &Context<Self>) -> Vec<AnyElement> {
        let genres = self.shown_genres(game, cx);
        let tags = tag_chips(&game.store_tags, &genres, &game.game_modes);
        if tags.is_empty() {
            return Vec::new();
        }
        let (shown, more) = if self.tags_expanded {
            (tags.len(), None)
        } else {
            chip_split(tags.len(), TAG_CHIPS)
        };
        let chips = tags.into_iter().take(shown).enumerate().map(|(i, tag)| {
            let label: SharedString = tag.into();
            let event = label.clone();
            Button::new(("steam-tag", i))
                .xsmall()
                .outline()
                .label(label.clone())
                .tooltip(t_args("game.details.show_tag", &[("tag", &label)]))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(super::GamePageEvent::ShowTag(event.clone()))
                }))
        });
        let toggle = match more {
            Some(n) => Some(
                Button::new("steam-tags-more")
                    .xsmall()
                    .ghost()
                    .label(t_args("game.details.more", &[("count", &n.to_string())])),
            ),
            None if self.tags_expanded => Some(
                Button::new("steam-tags-more")
                    .xsmall()
                    .ghost()
                    .label(t("game.details.fewer")),
            ),
            None => None,
        }
        .map(|b| {
            b.on_click(cx.listener(|this, _, _, cx| {
                this.tags_expanded = !this.tags_expanded;
                cx.notify();
            }))
        });
        vec![row(
            t("game.details.steam_tags"),
            h_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .flex_wrap()
                .children(chips)
                .children(toggle),
            muted,
        )]
    }

    /// The Links section: header with "Links" + right-aligned "Edit", followed
    /// by link pills (store page, compatibility sources, user links).
    fn render_links_block(&self, game: &GameInfo, muted: Hsla, cx: &Context<Self>) -> AnyElement {
        let store_url = game
            .store_url
            .clone()
            .or_else(|| self.extra.ready().and_then(|e| e.store_url.clone()))
            .filter(|u| !u.is_empty());
        let mut buttons: Vec<AnyElement> = Vec::new();
        if let Some(url) = store_url {
            let runner = self.id.runner;
            buttons.push(
                Button::new("link-store-page")
                    .xsmall()
                    .outline()
                    .icon(IconName::Store)
                    .label(t("game.menu.store_page"))
                    .on_click(move |_, window, cx| {
                        irori_ui::hooks::open_store_page(runner, url.clone(), window, cx)
                    })
                    .into_any_element(),
            );
        }
        let own = crate::links::of(&self.id, cx);
        let pages = known_links(self.steam_link.app_id(), self.compat.ready())
            .into_iter()
            .chain(own.iter().map(|l| (l.label(), l.url.clone())));
        for (i, (name, url)) in pages.enumerate() {
            let Some(url) = irori_ui::web_url(&url) else {
                continue;
            };
            buttons.push(
                Button::new(("game-link", i))
                    .xsmall()
                    .outline()
                    .icon(IconName::ExternalLink)
                    .label(name)
                    .tooltip(url.to_string())
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
            );
        }
        let id = self.id.clone();
        let lbl = super::caption(t("game.links.title"), muted);
        let mut edit = Button::new("game-links-edit").xsmall().ghost();
        edit = edit
            .icon(IconName::Pencil)
            .label(t("game.links.edit_short"));
        edit = edit
            .tooltip(t("game.links.edit"))
            .on_click(move |_, w, cx| {
                crate::links::open_links_dialog(id.clone(), w, cx);
            });
        let mut head = h_flex().w_full().items_center().justify_between();
        head = head.gap_2().child(lbl).child(edit);
        let mut box_ = v_flex().w_full().pt_2().gap_2().border_t_1();
        box_ = box_.border_color(cx.theme().border).child(head);
        if !buttons.is_empty() {
            let row = h_flex().w_full().min_w_0().gap_1p5().flex_wrap();
            box_ = box_.child(row.children(buttons));
        }
        box_.into_any_element()
    }

    /// The genres the page shows: the user's own, else the store page's,
    /// else the library's.
    pub(super) fn shown_genres(&self, game: &GameInfo, cx: &App) -> Vec<String> {
        let own = models(cx)
            .library
            .read(cx)
            .user
            .overrides
            .get(&self.id.key())
            .is_some_and(|o| o.genres.is_some());
        if own {
            return game.genres.clone();
        }
        self.extra
            .ready()
            .map(|e| e.genres.clone())
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| game.genres.clone())
    }

    /// The release date in the interface language, or as the store wrote it
    /// when it isn't a date.
    pub(super) fn release_date(&self, game: &GameInfo) -> Option<String> {
        let raw = self
            .extra
            .ready()
            .and_then(|e| e.release_date.clone())
            .or_else(|| game.release_date.clone())?;
        match parse_date(&raw) {
            Some(date) => Some(calendar_date(date, true)),
            None => Some(raw.trim().to_string()).filter(|d| d.len() >= 4),
        }
    }

    /// First and last played dates (playtime and achievements live in the Hero KPI strip).
    fn play_rows(
        &self,
        muted: Hsla,
        shows: &dyn Fn(DetailRow) -> bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let record = models(cx)
            .library
            .read(cx)
            .user
            .playtime
            .get(&self.id.key())
            .cloned();
        let now = unix_now() as i64;
        let mut rows = Vec::new();
        if let Some(last) = record
            .as_ref()
            .and_then(|r| r.last_played.as_deref())
            .filter(|_| shows(DetailRow::LastPlayed))
        {
            rows.push(row(
                t("game.info.last_played"),
                text(format_day(last, now)),
                muted,
            ));
        }
        if let Some(first) = record
            .as_ref()
            .and_then(|r| r.first_played.as_deref())
            .filter(|_| shows(DetailRow::FirstPlayed))
        {
            rows.push(row(
                t("game.info.first_played"),
                text(format_day(first, now)),
                muted,
            ));
        }
        rows
    }

    /// Folder (shortened with full path tooltip), version, language, Wine, saves and offline play.
    fn install_rows(
        &self,
        game: &GameInfo,
        muted: Hsla,
        shows: &dyn Fn(DetailRow) -> bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        // Steam picks the build and Proton, syncs saves and decides about
        // offline play for its games; Irori only knows where they are.
        let managed = self.id.runner.manages_installs();
        let b = backend(cx);
        match &game.install {
            Some(install) if game.is_installed => {
                if let Some(path) = game.install_path().filter(|_| shows(DetailRow::Location)) {
                    let full = path.display().to_string();
                    let short = shorten_install_path(&path);
                    let id = self.id.clone();
                    let mut loc = Button::new("open-install-path").xsmall().ghost();
                    loc = loc.px_0().icon(IconName::FolderOpen).label(short);
                    loc = loc.tooltip(full).max_w_full().min_w_0().flex_shrink(1.);
                    loc = loc.on_click(move |_, w, cx| ops::open_install_folder(&id, w, cx));
                    let val = h_flex().w_full().min_w_0().items_center().child(loc);
                    rows.push(row(t("game.common.location"), val, muted));
                }
                if managed && shows(DetailRow::Platform) {
                    rows.push(row(
                        t("game.common.platform"),
                        text(platform_label(install.platform)),
                        muted,
                    ));
                }
                let mut version = install.version.clone();
                if let Some(branch) = install.branch.as_ref().filter(|b| !b.is_empty()) {
                    version = format!("{version} ({branch})");
                }
                if install.pinned_version {
                    version =
                        t_args("game.info.version_pinned", &[("version", &version)]).to_string();
                }
                if !version.trim().is_empty() && shows(DetailRow::Version) {
                    rows.push(row(t("game.common.version"), text(version), muted));
                }
                if let Some(language) = install
                    .language
                    .as_ref()
                    .filter(|_| shows(DetailRow::Language))
                {
                    rows.push(row(
                        t("game.common.language"),
                        text(crate::load::language_name(language)),
                        muted,
                    ));
                }
                if install.platform.needs_wine() {
                    let settings = b.settings.game(&self.id);
                    let wine = if settings.wine_version.is_set() {
                        settings.wine_version.name.clone()
                    } else {
                        t("game.info.not_set").to_string()
                    };
                    if shows(DetailRow::Wine) {
                        rows.push(row("Wine", text(wine), muted));
                    }
                    if shows(DetailRow::Prefix) {
                        let prefix = irori_runtime::prefix_path(&b.settings.app(), &settings, game);
                        rows.push(row(
                            t("game.common.prefix"),
                            text(prefix.display().to_string()),
                            muted,
                        ));
                    }
                }
            }
            // The platforms on offer are among the game's tags.
            _ => {}
        }
        if !managed {
            if shows(DetailRow::Launcher) {
                rows.push(row(
                    t("game.info.launcher"),
                    text(self.id.runner.store_name()),
                    muted,
                ));
            }
            return rows;
        }
        let store_supports = b
            .store(self.id.runner)
            .is_some_and(|s| s.supports_cloud_saves());
        let saves = match CloudSupport::of(game, store_supports) {
            CloudSupport::Supported => {
                if b.settings.game(&self.id).auto_sync_saves {
                    t("game.info.saves_auto")
                } else {
                    t("game.info.saves_manual")
                }
            }
            CloudSupport::NotInstalled => t("game.info.saves_available"),
            CloudSupport::NativeBuild => t("game.info.saves_windows_only"),
            CloudSupport::StoreUnsupported | CloudSupport::GameUnsupported => {
                t("game.info.saves_not_supported")
            }
        };
        if shows(DetailRow::CloudSaves) {
            rows.push(row(t("game.info.cloud_saves"), text(saves), muted));
        }
        if shows(DetailRow::Offline) {
            rows.push(row(
                t("game.info.offline_play"),
                text(if game.can_run_offline {
                    t("game.info.offline_supported")
                } else {
                    t("game.info.offline_needs_connection")
                }),
                muted,
            ));
        }
        if let Some(app) = game
            .third_party_managed_app
            .as_ref()
            .filter(|_| shows(DetailRow::Launcher))
        {
            rows.push(row(t("game.info.launcher"), text(app.clone()), muted));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::chip_split;
    use irori_core::GameMode;

    #[test]
    fn tag_chips_leave_out_what_genres_and_modes_say() {
        crate::i18n::register();
        let tags: Vec<String> = [
            "Roguelike",
            "Action",
            "Co-op",
            "Singleplayer",
            "Great Soundtrack",
        ]
        .map(String::from)
        .to_vec();
        let genres = vec!["action".to_string()];
        assert_eq!(
            super::tag_chips(&tags, &genres, &[GameMode::Single, GameMode::Coop]),
            ["Roguelike", "Great Soundtrack"]
        );
        // A mode the page doesn't show keeps its tag.
        assert_eq!(
            super::tag_chips(&tags, &[], &[GameMode::Single]),
            ["Roguelike", "Action", "Co-op", "Great Soundtrack"]
        );
    }

    #[test]
    fn links_name_the_pages_sources_found() {
        use crate::hooks::{CompatibilityInfo, ReviewScore};
        assert!(super::known_links(None, None).is_empty());
        let info = CompatibilityInfo {
            pcgamingwiki_url: Some("https://www.pcgamingwiki.com/wiki/?curid=1".into()),
            protondb_url: Some("https://www.protondb.com/search?q=Hades".into()),
            scores: vec![ReviewScore::new(
                "IGDB",
                90,
                Some("https://www.igdb.com/games/hades".into()),
            )],
            ..Default::default()
        };
        let names: Vec<String> = super::known_links(Some(1145360), Some(&info))
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(
            names,
            ["SteamDB", "PCGamingWiki", "IGDB"],
            "not a search page"
        );
    }

    #[test]
    fn the_measured_size_stands_in_for_the_stores() {
        crate::i18n::register();
        use irori_core::util::format_bytes;
        let gib = 3 * 1024 * 1024 * 1024;
        assert_eq!(
            super::install_size_text(gib, "", Some(1)),
            format_bytes(gib)
        );
        assert_eq!(super::install_size_text(0, "2 GB", Some(gib)), "2 GB");
        let measured = super::install_size_text(0, " ", Some(gib));
        assert!(measured.contains(&format_bytes(gib)), "{measured}");
        assert_eq!(super::install_size_text(0, "", None), "");
        assert_eq!(super::install_size_text(0, "", Some(0)), "");
    }

    #[test]
    fn chips_past_the_limit_collapse() {
        assert_eq!(chip_split(2, 3), (2, None));
        assert_eq!(chip_split(4, 3), (4, None));
        assert_eq!(chip_split(12, 3), (3, Some(9)));
    }

    #[test]
    fn shorten_install_path_keeps_tail_components() {
        use std::path::Path;
        assert_eq!(
            super::shorten_install_path(Path::new("/home/edward/.steam/steamapps/common/Crisol")),
            "…/common/Crisol"
        );
        assert_eq!(
            super::shorten_install_path(Path::new("Games/Crisol")),
            "Games/Crisol"
        );
    }
}
