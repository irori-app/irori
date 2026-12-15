//! Selected-game Hero Banner and Missing Loader Banner for `Stores > Mods`.
//!
//! - Full Hero (`Explore` tab): `game.hero_art()` / `wide_cover_art()` backdrop
//!   with directional scrim, `art_cover`, version, active/available mod counts,
//!   integrated ready-loader badge, `Play modded`, `Play vanilla`, and quick
//!   `Profile` switcher.
//! - Compact bar (`Installed` / `Config` tabs): slim 1-row contextual header so
//!   installed lists and config forms keep maximum vertical space.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ObjectFit, ParentElement as _, SharedString,
    Styled as _, StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems,
};
use irori_core::GameInfo;
use irori_services::{ModStoreCard, format_compact_count};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hairline_strong};
use irori_ui::{backend, run};

use super::catalog::is_loader_card;
use super::{CatalogLoad, ModStoreSection, ui};

/// Max physical pixel width for the Hero backdrop so textures stay within 1024px atlas pages.
const HERO_ART_MAX_PX: u32 = 960;

impl ModStoreSection {
    pub(super) fn selected_game_info(&self) -> Option<Arc<GameInfo>> {
        let id = self.selected_game.as_ref()?;
        self.games.iter().find(|g| g.id() == *id).cloned()
    }

    fn installed_loader_summary(&self) -> Option<(String, Option<String>)> {
        let view = self.mods_view.as_ref()?;
        if let Some(loader) = view.list.mods.iter().find(|m| {
            m.enabled && {
                let lower = m.name.to_ascii_lowercase();
                lower.contains("bepinexpack") || lower == "melonloader"
            }
        }) {
            return Some((loader.name.clone(), loader.version.clone()));
        }
        if let Some(se) = &view.script_extender
            && se.available
        {
            return Some((se.name.to_string(), None));
        }
        None
    }

    fn missing_loader_card(&self) -> Option<ModStoreCard> {
        if self.installed_loader_summary().is_some() {
            return None;
        }
        let CatalogLoad::Ready(page) = &self.catalog else {
            return None;
        };
        page.cards
            .iter()
            .find(|c| is_loader_card(c) && c.installed_mod_id.is_none())
            .cloned()
    }

    pub(super) fn launch_selected_modded(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_game.clone() else {
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.launch(&gid, None, Vec::new()).await });
        window
            .spawn(cx, async move |cx| {
                if let Err(e) = task.await {
                    let _ = cx.update(|w, cx| ui::push_error_toast(&e, w, cx));
                }
            })
            .detach();
    }

    pub(super) fn launch_selected_vanilla(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_game.clone() else {
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.launch_game_vanilla(&gid).await });
        window
            .spawn(cx, async move |cx| {
                if let Err(e) = task.await {
                    let _ = cx.update(|w, cx| ui::push_error_toast(&e, w, cx));
                }
            })
            .detach();
    }

    fn render_profile_dropdown(&self, running: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let border = hairline_strong(cx);
        let active_name = self
            .mods_view
            .as_ref()
            .and_then(|v| {
                let active_id = v.list.active_profile.as_deref()?;
                v.list
                    .profiles
                    .iter()
                    .find(|p| p.id == active_id)
                    .map(|p| p.name.clone())
            })
            .unwrap_or_else(|| t("manage.mod_store.default_profile").to_string());
        let label = t_args(
            "manage.mod_store.profile_prefix",
            &[("name", active_name.as_str())],
        );

        let profiles: Vec<(String, String, bool)> = self
            .mods_view
            .as_ref()
            .map(|v| {
                if v.list.profiles.is_empty() {
                    vec![(
                        "default".to_string(),
                        t("manage.mod_store.default_profile").to_string(),
                        true,
                    )]
                } else {
                    v.list
                        .profiles
                        .iter()
                        .map(|p| {
                            let is_active = v.list.active_profile.as_deref() == Some(p.id.as_str());
                            (p.id.clone(), p.name.clone(), is_active)
                        })
                        .collect()
                }
            })
            .unwrap_or_else(|| {
                vec![(
                    "default".to_string(),
                    t("manage.mod_store.default_profile").to_string(),
                    true,
                )]
            });

        let sec = cx.entity().downgrade();
        let variant = ButtonCustomVariant::new(cx)
            .color(theme.secondary.opacity(0.85))
            .foreground(theme.foreground)
            .hover(theme.secondary_hover)
            .active(theme.secondary_active);

        Button::new("mod-hero-profile")
            .small()
            .custom(variant)
            .border_1()
            .border_color(border)
            .rounded_full()
            .disabled(running)
            .icon(IconName::Layers)
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (pid, name, active) in profiles.clone() {
                    let sec_click = sec.clone();
                    menu = menu.item(PopupMenuItem::new(name).checked(active).on_click(
                        move |_, w, cx| {
                            if !active {
                                let _ = sec_click.update(cx, |this, cx| {
                                    this.switch_profile(pid.clone(), w, cx);
                                });
                            }
                        },
                    ));
                }
                let sec_new = sec.clone();
                menu.separator().item(
                    PopupMenuItem::new(t("manage.mod_store.new_profile"))
                        .icon(Icon::new(IconName::Plus))
                        .on_click(move |_, w, cx| {
                            let _ = sec_new.update(cx, |this, cx| {
                                this.sub_view = super::ModStoreSubView::Installed;
                                this.detail_page = None;
                                this.show_new_profile = true;
                                this.load_installed(w, cx);
                                cx.notify();
                            });
                        }),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_game_hero(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let game = self.selected_game_info()?;
        let running = self.is_selected_running(cx);
        let active_mods = self
            .mods_view
            .as_ref()
            .map_or(0, |v| v.list.mods.iter().filter(|m| m.enabled).count());

        let cover_w = physical_width(rems(3.5), window);
        let cover_art = game
            .art_cover
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| game.art_square.as_deref().filter(|s| !s.is_empty()))
            .and_then(|u| art_img(u, cover_w, false, cx));

        let backdrop = game
            .hero_art()
            .or_else(|| game.wide_cover_art())
            .or_else(|| game.art_cover.as_deref().filter(|s| !s.is_empty()))
            .and_then(|u| art_img(u, HERO_ART_MAX_PX, false, cx));

        let (bg, fg, muted, muted_bg, success, radius, radius_lg, secondary) = {
            let theme = cx.theme();
            (
                theme.background,
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.success,
                theme.radius,
                theme.radius_lg,
                theme.secondary,
            )
        };
        let hairline = hairline_color(cx);

        let available_total = match &self.catalog {
            CatalogLoad::Ready(page) if page.total > 0 || !page.cards.is_empty() => {
                Some(page.total.max(page.cards.len()) as u64)
            }
            _ => None,
        };
        let mut meta_parts: Vec<String> = Vec::new();
        if let Some(ver) = game
            .version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            meta_parts.push(ver.to_string());
        }
        meta_parts.push(
            t_args(
                "manage.mod_store.active_count",
                &[("count", &active_mods.to_string())],
            )
            .to_string(),
        );
        if let Some(total) = available_total {
            let formatted = format_compact_count(total);
            meta_parts.push(
                t_args(
                    "manage.mod_store.available_count",
                    &[("count", formatted.as_str())],
                )
                .to_string(),
            );
        }
        let meta_line = meta_parts.join(" · ");

        let loader_badge = self.installed_loader_summary().map(|(name, ver)| {
            let text = match ver.as_deref().filter(|v| !v.is_empty()) {
                Some(v) => t_args(
                    "manage.mod_store.loader_ready",
                    &[("name", name.as_str()), ("version", v)],
                ),
                None => t_args(
                    "manage.mod_store.loader_ready_plain",
                    &[("name", name.as_str())],
                ),
            };
            ui::tonal_badge(text, success, Some(IconName::Zap), cx)
        });

        let right_actions: AnyElement = if !game.is_installed {
            ui::neutral_badge(t("manage.mod_store.not_installed"), None, false, cx)
                .into_any_element()
        } else {
            let vanilla_variant = ButtonCustomVariant::new(cx)
                .color(bg.opacity(0.55))
                .foreground(fg)
                .hover(bg.opacity(0.75))
                .active(bg.opacity(0.9));
            h_flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Button::new("mod-hero-play-modded")
                        .primary()
                        .small()
                        .rounded_full()
                        .icon(IconName::Play)
                        .disabled(running)
                        .label(t("manage.mod_store.play_modded"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.launch_selected_modded(w, cx);
                        })),
                )
                .child(
                    Button::new("mod-hero-play-vanilla")
                        .small()
                        .custom(vanilla_variant)
                        .border_1()
                        .border_color(fg.opacity(0.35))
                        .rounded_full()
                        .disabled(running)
                        .label(t("manage.mod_store.play_vanilla"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.launch_selected_vanilla(w, cx);
                        })),
                )
                .child(self.render_profile_dropdown(running, cx))
                .into_any_element()
        };

        Some(
            div()
                .relative()
                .w_full()
                .flex_shrink_0()
                .min_h(rems(7.25))
                .rounded(radius_lg)
                .overflow_hidden()
                .bg(secondary)
                .border_1()
                .border_color(hairline)
                .when_some(backdrop, |box_el, img| {
                    box_el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(img.size_full().object_fit(ObjectFit::Cover)),
                    )
                })
                // Directional left & right scrims keep text/buttons WCAG-legible while letting center art show.
                .child(div().absolute().inset_0().bg(linear_gradient(
                    90.,
                    linear_color_stop(bg.opacity(0.84), 0.0),
                    linear_color_stop(bg.opacity(0.0), 0.42),
                )))
                .child(div().absolute().inset_0().bg(linear_gradient(
                    270.,
                    linear_color_stop(bg.opacity(0.72), 0.0),
                    linear_color_stop(bg.opacity(0.0), 0.34),
                )))
                .child(
                    h_flex()
                        .relative()
                        .w_full()
                        .min_h(rems(7.25))
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_5()
                        .py_4()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_3p5()
                                .child(
                                    div()
                                        .w(rems(3.4))
                                        .h(rems(4.5))
                                        .flex_shrink_0()
                                        .rounded(radius)
                                        .overflow_hidden()
                                        .bg(muted_bg)
                                        .border_1()
                                        .border_color(hairline)
                                        .child(match cover_art {
                                            Some(img) => img
                                                .size_full()
                                                .object_fit(ObjectFit::Cover)
                                                .into_any_element(),
                                            None => div()
                                                .size_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_color(muted)
                                                .child(Icon::new(IconName::Gamepad2).small())
                                                .into_any_element(),
                                        }),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_lg()
                                                .font_bold()
                                                .text_color(fg)
                                                .truncate()
                                                .child(SharedString::from(game.title.clone())),
                                        )
                                        .child(
                                            h_flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(muted)
                                                        .child(meta_line),
                                                )
                                                .children(loader_badge),
                                        ),
                                ),
                        )
                        .child(right_actions),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_missing_loader_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let loader_card = self.missing_loader_card()?;
        let running = self.is_selected_running(cx);
        let busy = self.downloading_card_id.is_some();
        let is_downloading = self.downloading_card_id.as_deref() == Some(loader_card.id.as_str());
        let name = loader_card.name.clone();
        let msg = t_args(
            "manage.mod_store.loader_missing",
            &[("name", name.as_str())],
        );
        let btn_label = t_args(
            "manage.mod_store.install_loader",
            &[("name", name.as_str())],
        );
        let install_btn = Button::new("mod-hero-install-loader")
            .outline()
            .small()
            .rounded_full()
            .icon(IconName::Download)
            .loading(is_downloading)
            .disabled(running || busy)
            .label(btn_label)
            .on_click(cx.listener(move |this, _, w, cx| {
                this.download_card(loader_card.clone(), w, cx);
            }))
            .into_any_element();

        Some(ui::status_banner(
            "mod-store-missing-loader",
            IconName::TriangleAlert,
            cx.theme().warning,
            msg,
            Some(install_btn),
            cx,
        ))
    }
}
