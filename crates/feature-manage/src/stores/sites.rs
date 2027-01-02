//! Storefront website URLs and descriptions for [`super::StoresView`].

use gpui_kit::SharedString;
use irori_core::Runner;
use irori_ui::i18n::t;

/// A store's website.
pub(crate) struct StoreSite {
    pub url: &'static str,
    pub blurb: SharedString,
}

pub(crate) fn store_site(runner: Runner) -> Option<StoreSite> {
    Some(match runner {
        Runner::Legendary => StoreSite {
            url: "https://store.epicgames.com/",
            blurb: t("manage.stores.blurb.epic"),
        },
        Runner::Gog => StoreSite {
            url: "https://www.gog.com/",
            blurb: t("manage.stores.blurb.gog"),
        },
        Runner::Nile => StoreSite {
            url: "https://gaming.amazon.com/",
            blurb: t("manage.stores.blurb.amazon"),
        },
        Runner::Zoom => StoreSite {
            url: "https://www.zoom-platform.com/",
            blurb: t("manage.stores.blurb.zoom"),
        },
        Runner::Itch => StoreSite {
            url: "https://itch.io/",
            blurb: t("manage.stores.blurb.itch"),
        },
        Runner::GameJolt => StoreSite {
            url: "https://gamejolt.com/",
            blurb: t("manage.stores.blurb.gamejolt"),
        },
        Runner::Xbox => StoreSite {
            url: "https://www.xbox.com/games/store",
            blurb: t("manage.stores.blurb.xbox"),
        },
        Runner::Psn => StoreSite {
            url: "https://store.playstation.com/",
            blurb: t("manage.stores.blurb.psn"),
        },
        Runner::BattleNet => StoreSite {
            url: "https://shop.battle.net/",
            blurb: t("manage.stores.blurb.battlenet"),
        },
        // Steam uses the inline storefront, but has no legacy helper window.
        Runner::Steam
        | Runner::Sideload
        | Runner::Emulation
        | Runner::Launchers
        | Runner::Recomp
        | Runner::Extension(_) => {
            return None;
        }
    })
}

pub(crate) fn website_url_and_blurb(runner: Runner) -> Option<(&'static str, SharedString)> {
    if runner == Runner::Steam {
        return Some((
            "https://store.steampowered.com/",
            t("manage.stores.blurb.steam"),
        ));
    }
    store_site(runner).map(|s| (s.url, s.blurb))
}

/// Open `runner`'s storefront home page in the user's default browser.
pub(super) fn open_store_in_browser(runner: Runner, cx: &mut gpui_kit::App) {
    if let Some((url, _)) = website_url_and_blurb(runner)
        && let Some(valid) = irori_ui::web_url(url)
    {
        cx.open_url(&valid);
    }
}
