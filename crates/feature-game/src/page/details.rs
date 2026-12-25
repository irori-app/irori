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
use super::ui::{between_row, chip_btn, ghost_icon_btn, tag_pill};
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
                .rounded_full()
                .max_w_full()
                .min_w_0()
                .child(div().min_w_0().child(v))
        }))
        .when_some(more, |r, n| {
            r.child(tag_pill(
                Tag::secondary(),
                t_args("game.details.more", &[("count", &n.to_string())]),
            ))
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
pub(super) fn tag_chips<S: AsRef<str>>(
    tags: &[S],
    genres: &[String],
    modes: &[GameMode],
) -> Vec<String> {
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
        .map(AsRef::as_ref)
        .filter(|tag| !shown.contains(&tag_key(tag)))
        .filter(|tag| {
            GameMode::from_search(tag).is_none_or(|named| !named.iter().all(|m| modes.contains(m)))
        })
        .map(str::to_owned)
        .collect()
}

/// Numeric GOG product id suitable for GOGDB URLs (excludes synthetic entries
/// like `gog-redist`).
pub(super) fn gog_product_id(id: &irori_core::GameId) -> Option<&str> {
    (id.runner == Runner::Gog
        && !id.app_name.is_empty()
        && id.app_name.chars().all(|c| c.is_ascii_digit()))
    .then_some(id.app_name.as_ref())
}

/// The pages the Links row offers besides the store page and the user's
/// own, as name and address: GOGDB for a GOG game, else SteamDB for a game
/// with a Steam app, then the pages the compatibility sources found.
pub(super) fn known_links(
    gog_id: Option<&str>,
    steam_app: Option<u32>,
    compat: Option<&crate::hooks::CompatibilityInfo>,
) -> Vec<(String, String)> {
    let mut links = Vec::new();
    if let Some(id) = gog_id.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())) {
        links.push((
            "GOGDB".into(),
            format!("https://www.gogdb.org/product/{id}"),
        ));
    } else if let Some(app) = steam_app {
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
    /// Size badge for an installed game, or "Not installed".
    pub(super) fn install_size_badge(&self, game: &GameInfo) -> Option<SharedString> {
        let Some(i) = game.install.as_ref().filter(|_| game.is_installed) else {
            return (!game.is_installed).then(|| t("game.hero.not_installed"));
        };
        let s = install_size_text(i.install_size_bytes, &i.install_size, self.measured_size);
        (!s.is_empty()).then(|| SharedString::from(s))
    }

    /// Inspector Card 1: Installation & setup (size badge, install folder and
    /// prefix path pills, build/runtime rows, integrated sandbox card, and
    /// bordered `SetupCard`).
    pub(super) fn render_install_setup_card(
        &self,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, hidden) = (self.ink.panel_muted, crate::detail_rows::hidden(cx));
        // The path pills below the title stand in for these two rows.
        let show_location = DetailRow::Location.shown_in(&hidden);
        let show_prefix = DetailRow::Prefix.shown_in(&hidden);
        let paths = self.render_path_pills(game, show_location, show_prefix, cx);
        let shows = |row: DetailRow| {
            row.shown_in(&hidden) && !matches!(row, DetailRow::Location | DetailRow::Prefix)
        };
        let mut rows = self.install_rows(game, muted, &shows, cx);
        if (self.id.runner.manages_installs() || self.id.runner == Runner::Steam)
            && shows(DetailRow::Account)
            && let Some(store) = backend(cx).store(&self.id.runner)
            && let Some(acc) = store.game_account(&self.id.app_name)
        {
            let value = self.render_account_value(game, &store, &acc, cx);
            rows.push(row(t("game.info.account"), value, muted));
        }
        let (a, b) = ("game.inspector.install_setup", "game.inspector.setup");
        let ttl = div().min_w_0().child(super::section_title(
            t(if game.is_installed { a } else { b }),
            self.ink.text,
        ));
        let head = between_row()
            .child(ttl)
            .when_some(self.install_size_badge(game), |r, b| {
                r.child(tag_pill(Tag::secondary(), b))
            });
        let mut card = super::panel(self.ink.panel, cx)
            .p_4()
            .gap_3()
            .child(head)
            .children(paths);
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
        if self.id.runner == irori_core::Runner::Emulation {
            steam.push(crate::ra_link::render_detail_row(
                &self.id,
                self.ra_game_id,
                muted,
            ));
        }
        if shows(DetailRow::SteamReception) {
            steam.extend(self.reception_rows(&|l, v, m| row(l, v, m), muted));
        }
        if shows(DetailRow::AgeRating)
            && let Some(age) = self.render_age_rating_inline(game, cx)
        {
            steam.push(row(t("game.age_rating.title"), age, muted));
        }
        let links = shows(DetailRow::Links).then(|| self.render_links_block(game, muted, cx));
        let edit = ghost_icon_btn(
            "details-edit-rows",
            IconName::Settings2,
            t("game.details.edit_rows"),
        )
        .on_click(|_, w, cx| crate::detail_rows::open_detail_rows_dialog(w, cx));
        let ttl = super::section_title(t("game.info.details"), self.ink.text);
        let head = between_row()
            .pb_2()
            .child(div().min_w_0().child(ttl))
            .child(edit);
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
            .filter(|_| shows(DetailRow::Developer))
            .map(|e| e.developers.clone())
            .filter(|d| !d.is_empty())
        {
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
        } else if let Some(names) = self
            .extra
            .ready()
            .filter(|_| shows(DetailRow::Publisher))
            .map(|e| e.publishers.clone())
            .filter(|p| !p.is_empty())
        {
            rows.push(row(t("game.details.publisher"), chips(names), muted));
        }
        if shows(DetailRow::Series)
            && let Some(series) = self
                .extra
                .ready()
                .and_then(|e| e.series.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            rows.push(row(
                t("game.details.series"),
                chips(vec![series.to_owned()]),
                muted,
            ));
        }
        if shows(DetailRow::Themes)
            && let Some(themes) = self
                .extra
                .ready()
                .map(|e| e.themes.clone())
                .filter(|t| !t.is_empty())
        {
            rows.push(row(t("game.details.themes"), chips(themes), muted));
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
            chip_btn(("steam-tag", i), None, label.clone())
                .tooltip(t_args("game.details.show_tag", &[("tag", &label)]))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(super::GamePageEvent::ShowTag(event.clone()))
                }))
        });
        let toggle = more
            .map(|n| t_args("game.details.more", &[("count", &n.to_string())]))
            .or_else(|| self.tags_expanded.then(|| t("game.details.fewer")))
            .map(|label| {
                Button::new("steam-tags-more")
                    .xsmall()
                    .ghost()
                    .label(label)
                    .on_click(cx.listener(|this, _, _, cx| {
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

    pub(super) fn details_store_url(&self, game: &GameInfo) -> Option<String> {
        game.store_url
            .clone()
            .or_else(|| self.extra.ready().and_then(|e| e.store_url.clone()))
            .filter(|u| !u.is_empty())
    }

    pub(super) fn all_web_links(&self, cx: &App) -> Vec<(String, String)> {
        let own = crate::links::of(&self.id, cx);
        known_links(
            gog_product_id(&self.id),
            self.steam_link.app_id(),
            self.compat.ready(),
        )
        .into_iter()
        .chain(own.iter().map(|l| (l.label(), l.url.clone())))
        .filter_map(|(name, raw)| irori_ui::web_url(&raw).map(|url| (name, url)))
        .collect()
    }

    /// The Links section: header with "Links" + right-aligned "Edit", followed
    /// by link pills (store page, compatibility sources, user links).
    fn render_links_block(&self, game: &GameInfo, muted: Hsla, cx: &Context<Self>) -> AnyElement {
        let mut buttons: Vec<AnyElement> = Vec::new();
        if let Some(url) = self.details_store_url(game) {
            let runner = self.id.runner.clone();
            buttons.push(
                chip_btn(
                    "link-store-page",
                    Some(IconName::Store),
                    t("game.menu.store_page"),
                )
                .on_click(move |_, window, cx| {
                    irori_ui::hooks::open_store_page(runner.clone(), url.clone(), window, cx)
                })
                .into_any_element(),
            );
        }
        let has_own = !crate::links::of(&self.id, cx).is_empty();
        for (i, (name, url)) in self.all_web_links(cx).into_iter().enumerate() {
            buttons.push(
                chip_btn(("game-link", i), Some(IconName::ExternalLink), name.into())
                    .tooltip(url.to_string())
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
            );
        }
        let id = self.id.clone();
        let lbl = super::caption(t("game.links.title"), muted);
        let mut edit = Button::new("game-links-edit")
            .xsmall()
            .ghost()
            .rounded_full();
        edit = if has_own {
            edit.icon(IconName::Pencil)
                .accessibility_label(t("game.links.edit"))
        } else {
            edit.icon(IconName::Plus).label(t("game.links.add"))
        };
        edit = edit
            .tooltip(t("game.links.edit"))
            .on_click(move |_, w, cx| {
                crate::links::open_links_dialog(id.clone(), w, cx);
            });
        let head = between_row().child(lbl).child(edit);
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
        let mut add = |k, v: String| rows.push(row(t(k), text(v), muted));
        if let Some(rec) = &record {
            if let Some(d) = rec
                .last_played
                .as_deref()
                .filter(|_| shows(DetailRow::LastPlayed))
            {
                add("game.info.last_played", format_day(d, now));
            }
            if let Some(d) = rec
                .first_played
                .as_deref()
                .filter(|_| shows(DetailRow::FirstPlayed))
            {
                add("game.info.first_played", format_day(d, now));
            }
            if let Some(count) = rec.play_count.filter(|&c| c > 0) {
                add("game.info.play_count", count.to_string());
            }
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
        let add = |rows: &mut Vec<AnyElement>, label: SharedString, val: SharedString| {
            rows.push(row(label, text(val), muted));
        };
        if let Some(install) = game.install.as_ref().filter(|_| game.is_installed) {
            if let Some(path) = game.install_path().filter(|_| shows(DetailRow::Location)) {
                let (full, short, id) = (
                    path.display().to_string(),
                    shorten_install_path(&path),
                    self.id.clone(),
                );
                let mut loc = Button::new("open-install-path").xsmall().ghost();
                loc = loc.px_0().icon(IconName::FolderOpen).label(short);
                loc = loc.tooltip(full).max_w_full().min_w_0().flex_shrink(1.);
                loc = loc.on_click(move |_, w, cx| ops::open_install_folder(&id, w, cx));
                rows.push(row(
                    t("game.common.location"),
                    h_flex().w_full().min_w_0().items_center().child(loc),
                    muted,
                ));
            }
            if managed && shows(DetailRow::Platform) {
                add(
                    &mut rows,
                    t("game.common.platform"),
                    platform_label(install.platform),
                );
            }
            let mut version = install.version.clone();
            if let Some(branch) = install.branch.as_ref().filter(|b| !b.is_empty()) {
                version = format!("{version} ({branch})");
            }
            if install.pinned_version {
                version = t_args("game.info.version_pinned", &[("version", &version)]).to_string();
            }
            if !version.trim().is_empty() && shows(DetailRow::Version) {
                add(&mut rows, t("game.common.version"), version.into());
            }
            if let Some(lang) = install
                .language
                .as_ref()
                .filter(|_| shows(DetailRow::Language))
            {
                add(
                    &mut rows,
                    t("game.common.language"),
                    crate::load::language_name(lang).into(),
                );
            }
            if managed && install.platform.needs_wine() {
                let settings = b.settings.game(&self.id);
                if shows(DetailRow::Wine) {
                    let wine = if settings.wine_version.is_set() {
                        settings.wine_version.name.clone().into()
                    } else {
                        t("game.info.not_set")
                    };
                    add(&mut rows, "Wine".into(), wine);
                }
                if shows(DetailRow::Prefix) {
                    use irori_services_prefixes::PrefixServiceExt as _;
                    let prefix = irori_runtime::prefix_path(&b.settings.app(), &settings, game);
                    let display = b
                        .prefix_display_name(&prefix)
                        .unwrap_or_else(|| prefix.display().to_string());
                    add(&mut rows, t("game.common.prefix"), display.into());
                }
            }
        }
        if !managed {
            if shows(DetailRow::Launcher) && self.id.runner.has_client() {
                add(
                    &mut rows,
                    t("game.info.launcher"),
                    self.id.runner.store_name().into(),
                );
            }
            return rows;
        }
        let store_supports = b
            .store(&self.id.runner)
            .is_some_and(|s| s.supports_cloud_saves());
        let (saves_tag, saves_lbl) = match CloudSupport::of(game, store_supports) {
            CloudSupport::Supported => {
                if b.settings.game(&self.id).auto_sync_saves {
                    (Tag::success(), t("game.info.saves_auto"))
                } else {
                    (Tag::secondary(), t("game.info.saves_manual"))
                }
            }
            CloudSupport::NotInstalled => (Tag::secondary(), t("game.info.saves_available")),
            CloudSupport::NativeBuild => (Tag::secondary(), t("game.info.saves_windows_only")),
            CloudSupport::StoreUnsupported | CloudSupport::GameUnsupported => {
                (Tag::secondary(), t("game.info.saves_not_supported"))
            }
        };
        if shows(DetailRow::CloudSaves) {
            rows.push(row(
                t("game.info.cloud_saves"),
                tag_pill(saves_tag, saves_lbl),
                muted,
            ));
        }
        if shows(DetailRow::Offline) {
            let (tag, lbl) = if game.can_run_offline {
                (Tag::success(), t("game.info.offline_supported"))
            } else {
                (Tag::warning(), t("game.info.offline_needs_connection"))
            };
            rows.push(row(t("game.info.offline_play"), tag_pill(tag, lbl), muted));
        }
        if let Some(app) = game
            .third_party_managed_app
            .as_ref()
            .filter(|_| shows(DetailRow::Launcher))
        {
            add(&mut rows, t("game.info.launcher"), app.clone().into());
        }
        rows
    }
}

mod account_picker;

#[cfg(test)]
mod tests;
