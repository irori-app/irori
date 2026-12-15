//! Unified read-only Details & Compatibility block for the Hero Game Page,
//! merging ProtonDB / Steam Deck / controller / runtime build with technical
//! installation metadata (`Install size`, `Version`, `Install folder`) without
//! duplicating Hero stats (`Playtime`, `Last played`, `Store`, `Released`,
//! `Review score`).

use gpui_kit::component::{StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, div, rems,
};
use irori_core::{ControllerSupport, GameInfo, InstallPlatform};
use irori_ui::i18n::t;

use super::{col, shorten_path, trunc};
use crate::view::page::header::{compat_pill, deck_badge, protondb_color};
use crate::view::{BigPictureView, Colors};

/// Formatted install size when store metadata or byte count provides one.
pub(crate) fn raw_install_size(game: &GameInfo) -> Option<String> {
    let install = game.install.as_ref()?;
    let size = install.install_size.trim();
    if !size.is_empty() {
        Some(size.to_string())
    } else {
        (install.install_size_bytes > 0)
            .then(|| irori_core::util::format_bytes(install.install_size_bytes))
    }
}

fn system_name(game: &GameInfo) -> Option<String> {
    game.system
        .as_deref()
        .and_then(irori_engines::systems::get)
        .map(|s| s.name.clone())
}

/// Concise platform compatibility summary.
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

fn kv_rows(rows: Vec<(SharedString, AnyElement)>, c: Colors) -> AnyElement {
    let len = rows.len();
    col()
        .children(rows.into_iter().enumerate().map(|(ix, (label, val))| {
            let label_el = trunc(label)
                .w(rems(9.2))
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

impl BigPictureView {
    /// Unified read-only "Details & Compatibility" section for the Hero right column.
    pub(crate) fn render_details_compat_section(
        &self,
        game: &GameInfo,
        c: Colors,
        cx: &App,
    ) -> AnyElement {
        let compat = self.page.as_ref().and_then(|p| p.extras.compat);
        let extra = self.page.as_ref().and_then(|p| p.extras.extra.as_ref());
        let install = game.install.as_ref();

        let mut rows: Vec<(SharedString, AnyElement)> = Vec::new();
        let push_text = |rows: &mut Vec<(SharedString, AnyElement)>, k: &str, v: Option<String>| {
            if let Some(val) = v.filter(|s| !s.trim().is_empty()) {
                rows.push((t(k), trunc(val).into_any_element()));
            }
        };

        let developer = game.developer.clone().or_else(|| {
            extra
                .filter(|e| !e.developers.is_empty())
                .map(|e| e.developers.join(", "))
        });
        let publisher = game.publisher.clone();
        push_text(&mut rows, "bigpicture.details.developer", developer);
        push_text(&mut rows, "bigpicture.details.publisher", publisher);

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

        if let Some(support) = game.controller_support {
            let key = match support {
                ControllerSupport::Full => "bigpicture.details.controller_full",
                ControllerSupport::Partial => "bigpicture.details.controller_partial",
            };
            push_text(
                &mut rows,
                "bigpicture.details.controller",
                Some(t(key).to_string()),
            );
        }

        push_text(
            &mut rows,
            "bigpicture.page.compat_platform",
            Some(platform_compat_label(game).to_string()),
        );

        let multi: Vec<&str> = game
            .platforms
            .iter()
            .filter(|p| **p != InstallPlatform::Browser)
            .map(|p| p.label())
            .collect();
        if game.platforms.len() > 1 && !multi.is_empty() {
            push_text(
                &mut rows,
                "bigpicture.details.platform",
                Some(multi.join(", ")),
            );
        }

        let ok = t("bigpicture.page.compat_supported").to_string();
        if game.can_run_offline {
            push_text(
                &mut rows,
                "bigpicture.page.compat_offline",
                Some(ok.clone()),
            );
        }
        if game.cloud_save_enabled {
            push_text(&mut rows, "bigpicture.page.compat_cloud_saves", Some(ok));
        }
        push_text(&mut rows, "bigpicture.details.system", system_name(game));

        // Technical installation info (moved from Overview KPIs to here).
        push_text(
            &mut rows,
            "bigpicture.page.install_size",
            raw_install_size(game),
        );
        push_text(
            &mut rows,
            "bigpicture.details.version",
            install.map(|i| i.version.clone()),
        );
        let path = install
            .filter(|i| !i.install_path.trim().is_empty())
            .map(|i| shorten_path(&i.install_path));
        push_text(&mut rows, "bigpicture.page.install_path", path);

        col()
            .gap_2()
            .child(
                div()
                    .text_base()
                    .font_bold()
                    .text_color(c.foreground)
                    .child(t("bigpicture.page.details_compat")),
            )
            .child(kv_rows(rows, c))
            .into_any_element()
    }
}
