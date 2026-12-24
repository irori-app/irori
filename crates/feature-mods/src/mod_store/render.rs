//! Root `Render` implementation for [`ModStoreSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Size, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ExternalPaths, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, Styled as _, Window, div,
};
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{cap_icon_btn, muted_sm};

use super::scope::GameScope;
use super::{ModStoreSection, ModStoreSubView, ui};

impl Render for ModStoreSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Content, &self.focus_handle, window, cx);
        let running = self.is_selected_running(cx);
        let show_rail = !(self.detail_page.is_some() && ui::window_rem_width(window) < 68.0);
        let rail = show_rail.then(|| self.render_game_rail(window, cx));
        let mut right = v_flex().flex_1().min_w_0().h_full().min_h_0().gap_3();

        let c = UiColors::of(cx);
        if let Some(gid) = &self.selected_game
            && let Some(pill) = crate::collection_modal::render_active_collection_pill(
                "ms-coll-pill",
                gid,
                false,
                cx,
            )
        {
            right = right.child(h_flex().justify_end().child(pill));
        }
        if running {
            right = right.child(ui::status_banner(
                "mod-store-running-lock",
                IconName::TriangleAlert,
                c.warning,
                t("manage.mod_store.running_lock"),
                None,
                cx,
            ));
        }

        if let Some(banner) = self.render_bulk_progress_banner(cx) {
            right = right.child(banner);
        }
        if let Some(banner) = self.render_bulk_failure_banner(cx) {
            right = right.child(banner);
        }

        if let Some(prog) = &self.nexus_download_progress {
            right = right.child(ui::nexus_download_banner(prog, cx));
        } else if let Some((mod_name, _)) = &self.waiting_nxm {
            let dismiss_btn = cap_icon_btn(
                "mod-store-dismiss-nxm",
                Size::XSmall,
                IconName::X,
                t("manage.mod_store.cancel"),
                cx.listener(|this, _, _, cx| {
                    this.waiting_nxm = None;
                    cx.notify();
                }),
            )
            .into_any_element();
            right = right.child(ui::status_banner(
                "mod-store-waiting-nxm",
                IconName::Loader,
                c.primary,
                t_args(
                    "manage.mod_store.waiting_nxm",
                    &[("name", mod_name.as_str())],
                ),
                Some(dismiss_btn),
                cx,
            ));
        }

        let body: AnyElement = if self.selected_game.is_none() {
            let empty_msg = match &self.scope {
                GameScope::Collection(_) => t("manage.mod_store.no_games_in_collection"),
                _ => t("manage.mod_store.no_games"),
            };
            muted_sm(empty_msg, cx).p_6().into_any_element()
        } else if self.detail_page.is_some() {
            self.render_detail_page(window, cx)
        } else {
            match self.sub_view {
                ModStoreSubView::Catalog => self.render_catalog(window, cx),
                ModStoreSubView::Installed => self.render_installed(window, cx),
                ModStoreSubView::Config => v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_3()
                    .children(self.render_game_hero(window, cx))
                    .child(
                        div()
                            .id("mod-store-config-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(self.render_config_editor(window, cx)),
                    )
                    .into_any_element(),
            }
        };

        h_flex()
            .image_cache(self.images.clone())
            .id("mod-store-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .min_h_0()
            .items_stretch()
            .gap_3p5()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if window.has_active_dialog(cx) {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let mods = event.keystroke.modifiers;
                if key == "escape" {
                    if this.detail_page.is_some() {
                        this.close_detail_page(cx);
                    } else if this.sub_view == ModStoreSubView::Catalog
                        && this.selection.is_active()
                    {
                        this.selection.end();
                        cx.notify();
                    } else if this.sub_view == ModStoreSubView::Installed
                        && this.installed_selection.is_active()
                    {
                        this.installed_selection.end();
                        cx.notify();
                    }
                } else if key.eq_ignore_ascii_case("a")
                    && (mods.control || mods.platform)
                    && !mods.alt
                    && !mods.shift
                {
                    if this.sub_view == ModStoreSubView::Catalog
                        && this.detail_page.is_none()
                        && this.selection.is_active()
                    {
                        this.select_all_eligible(window, cx);
                    } else if this.sub_view == ModStoreSubView::Installed
                        && this.installed_selection.is_active()
                    {
                        this.select_all_installed(cx);
                    }
                }
            }))
            .on_drop(cx.listener(Self::on_paths_dropped))
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style
                    .bg(cx.theme().drop_target)
                    .rounded(cx.theme().radius_lg)
            })
            .children(rail)
            .child(right.child(body))
            .into_any_element()
    }
}
