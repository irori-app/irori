//! Compatibility and Details tabs for the Big Picture game info pane, plus
//! shared metadata formatters and key-value card layout.

use gpui_kit::component::{StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, div, rems,
};
use irori_core::{ControllerSupport, GameInfo, InstallPlatform};
use irori_ui::i18n::t;
use irori_ui::models;

use super::{card_box, col, shorten_path, trunc};
use crate::layout::Metrics;
use crate::text::{self, store_name};
use crate::view::page::header::{compat_pill, deck_badge, genres, protondb_color, release_date};
use crate::view::{BigPictureView, Colors};

/// Formatted install size when store metadata or byte count provides one.
pub(in crate::view::page) fn raw_install_size(game: &GameInfo) -> Option<String> {
    let install = game.install.as_ref()?;
    let size = install.install_size.trim();
    if !size.is_empty() {
        Some(size.to_string())
    } else {
        (install.install_size_bytes > 0)
            .then(|| irori_core::util::format_bytes(install.install_size_bytes))
    }
}

pub(in crate::view::page) fn quick_facts(game: &GameInfo) -> Vec<(SharedString, SharedString)> {
    let mut facts = Vec::new();
    let mut push = |key: &str, value: Option<String>| {
        if let Some(v) = value.filter(|s| !s.trim().is_empty()) {
            facts.push((t(key), SharedString::from(v)));
        }
    };
    push("bigpicture.details.developer", game.developer.clone());
    push("bigpicture.details.publisher", game.publisher.clone());
    push(
        "bigpicture.details.released",
        release_date(game).map(|d| d.chars().take(10).collect()),
    );
    if let Some(support) = game.controller_support {
        let key = match support {
            ControllerSupport::Full => "bigpicture.details.controller_full",
            ControllerSupport::Partial => "bigpicture.details.controller_partial",
        };
        facts.push((t("bigpicture.details.controller"), t(key)));
    }
    facts.push((t("bigpicture.details.store"), store_name(game.runner())));
    facts
}

fn kv_table(rows: Vec<(SharedString, AnyElement)>, label_w: f32, c: Colors) -> AnyElement {
    let len = rows.len();
    card_box(c)
        .px_4()
        .py_1()
        .children(rows.into_iter().enumerate().map(|(ix, (label, val))| {
            let label_el = trunc(label)
                .w(rems(label_w))
                .flex_shrink_0()
                .text_sm()
                .text_color(c.muted_foreground);
            h_flex()
                .w_full()
                .min_w_0()
                .gap_4()
                .py_2()
                .items_center()
                .when(ix + 1 < len, |d| {
                    d.border_b_1().border_color(c.foreground.opacity(0.08))
                })
                .child(label_el)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .text_sm()
                        .font_medium()
                        .text_color(c.foreground)
                        .child(val),
                )
        }))
        .into_any_element()
}

fn system_name(game: &GameInfo) -> Option<String> {
    game.system
        .as_deref()
        .and_then(irori_engines::systems::get)
        .map(|s| s.name.clone())
}

/// Concise platform compatibility summary for the Compatibility tab.
fn platform_compat_label(game: &GameInfo) -> SharedString {
    if let Some(name) = system_name(game) {
        return name.into();
    }
    if game.is_linux_native || game.platforms.contains(&InstallPlatform::Linux) {
        return t("bigpicture.page.compat_linux_native");
    }
    if game.is_mac_native || game.platforms.contains(&InstallPlatform::Mac) {
        return t("bigpicture.page.compat_mac_native");
    }
    t("bigpicture.page.compat_windows_proton")
}

impl BigPictureView {
    pub(super) fn render_compatibility_tab(
        &self,
        game: &GameInfo,
        c: Colors,
        m: Metrics,
        cx: &App,
    ) -> AnyElement {
        let compat = self.page.as_ref().and_then(|p| p.extras.compat);
        let mut rows: Vec<(SharedString, AnyElement)> = Vec::new();
        if let Some(tier) = compat.and_then(|cc| cc.protondb) {
            let pill = compat_pill(None, true, tier.into(), protondb_color(tier, c), c, cx);
            rows.push(("ProtonDB".into(), pill));
        }
        if let Some((icon, label, color)) = compat
            .and_then(|cc| cc.steam_deck)
            .and_then(|s| deck_badge(s, c))
        {
            rows.push((
                "Steam Deck".into(),
                compat_pill(Some(icon), false, label, color, c, cx),
            ));
        }
        let mut push = |k: &str, v: Option<SharedString>| {
            if let Some(val) = v {
                rows.push((t(k), trunc(val).into_any_element()));
            }
        };
        let multi: Vec<&str> = game
            .platforms
            .iter()
            .filter(|p| **p != InstallPlatform::Browser)
            .map(|p| p.label())
            .collect();
        let ctrl = t(match game.controller_support {
            Some(ControllerSupport::Full) => "bigpicture.details.controller_full",
            Some(ControllerSupport::Partial) => "bigpicture.details.controller_partial",
            None => "bigpicture.page.compat_controller_unknown",
        });
        let ok = t("bigpicture.page.compat_supported");
        push("bigpicture.details.controller", Some(ctrl));
        push(
            "bigpicture.page.compat_platform",
            Some(platform_compat_label(game)),
        );
        let multi_val =
            (game.platforms.len() > 1 && !multi.is_empty()).then(|| multi.join(", ").into());
        push("bigpicture.details.platform", multi_val);
        push(
            "bigpicture.page.compat_offline",
            game.can_run_offline.then(|| ok.clone()),
        );
        push(
            "bigpicture.page.compat_cloud_saves",
            game.cloud_save_enabled.then_some(ok),
        );
        push("bigpicture.details.store", Some(store_name(game.runner())));
        push(
            "bigpicture.details.system",
            system_name(game).map(Into::into),
        );
        push(
            "bigpicture.page.compat_rating",
            game.rating.map(|s| format!("{s} / 100").into()),
        );
        col()
            .gap_3()
            .child(kv_table(rows, 11.5_f32.min(m.width * 0.17), c))
            .when(compat.is_none(), |d| {
                d.child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.page.compat_cache_note")),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_details_tab(
        &self,
        game: &GameInfo,
        c: Colors,
        m: Metrics,
        cx: &App,
    ) -> AnyElement {
        let library = models(cx).library.read(cx);
        let id = game.id();
        let minutes = library.playtime_minutes(&id);
        let g_list = genres(game);
        let install = game.install.as_ref();
        let mut rows: Vec<(SharedString, AnyElement)> = Vec::new();
        let mut push = |k: &str, v: Option<String>| {
            if let Some(v) = v.filter(|s| !s.trim().is_empty()) {
                rows.push((
                    t(k),
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .child(v)
                        .into_any_element(),
                ));
            }
        };
        let released = release_date(game).map(|d| d.chars().take(10).collect());
        let played = library
            .last_played(&id)
            .and_then(text::last_played)
            .map(Into::into);
        let path = install
            .filter(|i| !i.install_path.trim().is_empty())
            .map(|i| shorten_path(&i.install_path));
        push("bigpicture.details.developer", game.developer.clone());
        push("bigpicture.details.publisher", game.publisher.clone());
        push("bigpicture.details.released", released);
        push(
            "bigpicture.details.genres",
            (!g_list.is_empty()).then(|| g_list.join(", ")),
        );
        push(
            "bigpicture.details.store",
            Some(store_name(game.runner()).to_string()),
        );
        push("bigpicture.details.system", system_name(game));
        push(
            "bigpicture.details.playtime",
            (minutes > 0).then(|| text::playtime(minutes).to_string()),
        );
        push("bigpicture.details.last_played", played);
        push(
            "bigpicture.details.version",
            install.map(|i| i.version.clone()),
        );
        push("bigpicture.details.size", raw_install_size(game));
        push(
            "bigpicture.details.platform",
            install.map(|i| i.platform.label().to_string()),
        );
        push("bigpicture.page.install_path", path);
        kv_table(rows, 10.5_f32.min(m.width * 0.16), c)
    }
}
