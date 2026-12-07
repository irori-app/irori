//! "In games" tab helpers for [`ButtonMapPanel`]: global enable switch, named
//! button remap profile toolbar, and Steam Launch Options card (combining
//! `SDL_GAMECONTROLLERCONFIG_FILE` with MangoHud / Metal HUD automatically).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_bigpicture::gamepad::ControllerInfo;
use irori_core::Paths;
use irori_core::controller_prefs::{
    ControllerPrefs, DEFAULT_GAME_PROFILE_ID, steam_env_prefix_for_profile_file,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::{ButtonMapPanel, ProfileNameMode};

impl ButtonMapPanel {
    pub(super) fn render_games_toolbar(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, muted_fg, fg, primary, bg, radius_lg) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.primary,
            theme.background,
            theme.radius_lg,
        );

        let enabled = prefs.game_remap_enabled;
        let active_id = prefs.active_game_profile_id().to_owned();
        let active_name = Self::active_profile_display_name(prefs);
        let is_custom_profile = active_id != DEFAULT_GAME_PROFILE_ID;
        let controller_key = pad.identity().profile_key();
        let has_remaps = prefs.profile_has_remaps(&active_id, &controller_key);

        let enable_group = h_flex()
            .gap_2p5()
            .items_center()
            .child(
                Switch::new("controller-games-enabled")
                    .checked(enabled)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.set_game_remap_enabled(*checked, cx);
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(t("settings.controller_map.games.enable")),
            )
            .child(if enabled {
                Tag::primary()
                    .xsmall()
                    .outline()
                    .child(t("settings.controller_map.games.enabled_tag"))
            } else {
                Tag::secondary()
                    .xsmall()
                    .outline()
                    .child(t("settings.controller_map.games.disabled_tag"))
            });

        let panel_view = cx.entity().downgrade();
        let default_label = t("settings.controller_map.games.profile_default");
        let profile_choices: Vec<(String, SharedString)> =
            std::iter::once((DEFAULT_GAME_PROFILE_ID.to_owned(), default_label))
                .chain(
                    prefs
                        .game_profiles
                        .iter()
                        .map(|p| (p.id.clone(), SharedString::from(p.name.clone()))),
                )
                .collect();
        let current_for_menu = active_id.clone();

        let profile_dropdown = Button::new("controller-game-profile-select")
            .debug_selector(|| "controller-game-profile-select".into())
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .label(active_name.clone())
            .dropdown_menu(move |mut menu, _, _| {
                for (id, label) in &profile_choices {
                    let panel_view = panel_view.clone();
                    let id_clone = id.clone();
                    let checked = *id == current_for_menu;
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(
                        move |_, _, cx| {
                            let _ = panel_view.update(cx, |this, cx| {
                                this.select_game_profile(Some(id_clone.clone()), cx);
                            });
                        },
                    ));
                }
                menu
            });

        let clone_src = active_id.clone();
        let rename_id = active_id.clone();
        let rename_current = active_name.to_string();
        let reset_id = active_id.clone();
        let reset_name = active_name.clone();
        let reset_key = controller_key.clone();

        let profile_actions = h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.games.profile_label")),
            )
            .child(profile_dropdown)
            .child(
                Button::new("controller-profile-new")
                    .debug_selector(|| "controller-profile-new".into())
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::Plus)
                    .label(t("settings.controller_map.games.profile_new"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_profile_create(None, window, cx);
                    })),
            )
            .child(
                Button::new("controller-profile-duplicate")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::Copy)
                    .tooltip(t("settings.controller_map.games.profile_duplicate"))
                    .accessibility_label(t("settings.controller_map.games.profile_duplicate"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_profile_create(Some(clone_src.clone()), window, cx);
                    })),
            )
            .when(is_custom_profile, |row| {
                row.child(
                    Button::new("controller-profile-rename")
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::Pencil)
                        .tooltip(t("settings.controller_map.games.profile_rename"))
                        .accessibility_label(t("settings.controller_map.games.profile_rename"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_profile_rename(
                                rename_id.clone(),
                                rename_current.clone(),
                                window,
                                cx,
                            );
                        })),
                )
                .child(
                    Button::new("controller-profile-delete")
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::Trash)
                        .tooltip(t("settings.controller_map.games.profile_delete"))
                        .accessibility_label(t("settings.controller_map.games.profile_delete"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.delete_active_game_profile(window, cx);
                        })),
                )
            })
            .when(has_remaps, |row| {
                row.child(
                    Button::new("controller-profile-reset")
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::RotateCcw)
                        .label(t("settings.controller_map.games.reset"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let mut next = ButtonMapPanel::prefs(cx);
                            next.clear_game_profile(&reset_id, &reset_key);
                            ButtonMapPanel::save(next, cx);
                            this.stop_editing(cx);
                            window.push_notification(
                                Notification::info(t_args(
                                    "settings.controller_map.games.profile_reset_toast",
                                    &[("profile", reset_name.as_ref())],
                                )),
                                cx,
                            );
                        })),
                )
            });

        let inline_name_editor = self.profile_name_mode.as_ref().map(|mode| {
            let confirm_label = match mode {
                ProfileNameMode::Create { .. } => t("settings.controller_map.games.profile_create"),
                ProfileNameMode::Rename { .. } => {
                    t("settings.controller_map.games.profile_save_name")
                }
            };
            h_flex()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(primary.opacity(0.3))
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w(rems(12.0))
                        .max_w(rems(24.0))
                        .child(Input::new(&self.profile_name_input).small()),
                )
                .child(
                    Button::new("controller-profile-name-save")
                        .primary()
                        .small()
                        .rounded_full()
                        .icon(IconName::Check)
                        .label(confirm_label)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_profile_name(window, cx);
                        })),
                )
                .child(
                    Button::new("controller-profile-name-cancel")
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(IconName::X)
                        .label(t("settings.common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_profile_name(cx);
                        })),
                )
        });

        let hint_text = if enabled {
            t("settings.controller_map.games.per_game_hint")
        } else {
            t("settings.controller_map.games.disabled_note")
        };

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded(radius_lg)
            .bg(bg.opacity(0.45))
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(enable_group)
                    .child(profile_actions),
            )
            .children(inline_name_editor)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(Icon::new(IconName::Info).xsmall().text_color(muted_fg))
                    .child(div().text_xs().text_color(muted_fg).child(hint_text)),
            )
            .into_any_element()
    }

    pub(super) fn render_steam_launch_card(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, muted_fg, fg, primary, bg, muted_bg, radius, radius_lg) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.primary,
            theme.background,
            theme.muted,
            theme.radius,
            theme.radius_lg,
        );
        let mono_font = theme.mono_font_family.clone();
        let active_id = prefs.active_game_profile_id().to_owned();
        let profile_name = Self::active_profile_display_name(prefs);
        let paths = Paths::get();
        let profile_file = paths.controller_profile_file(&active_id);
        let ctrl_prefix = steam_env_prefix_for_profile_file(&profile_file);

        // Use the single canonical Steam Launch Options composer so Controller,
        // MangoHud / Metal HUD, MAKO / lsfg-vk / Smooth Motion, and vkBasalt
        // all combine identically across every screen in Irori.
        let mut app = (*models(cx).settings.read(cx).app).clone();
        app.controller = prefs.clone();
        let comp = irori_services::steam_launch_compose::compose_steam_launch_for_settings(
            &app,
            &app.game,
            &irori_services::steam_launch_compose::SteamLaunchScope::Global,
            self.has_mangohud_bin,
            crate::steam_launch_bar::cached_mako_bin(),
            &[],
        );
        let extra_badges: Vec<SharedString> = comp
            .features
            .iter()
            .filter(|f| {
                !matches!(
                    f,
                    irori_services::steam_launch_compose::SteamLaunchFeature::Controller(_)
                )
            })
            .map(crate::steam_launch_bar::feature_badge_label)
            .collect();
        let hud_badge =
            (!extra_badges.is_empty()).then(|| SharedString::from(extra_badges.join(" · ")));
        let snippet = comp
            .command
            .unwrap_or_else(|| format!("{ctrl_prefix} %command%"));

        let badge_label = format!("{} · {}", profile_name, pad.name);
        let copy_label = t("settings.controller_map.games.steam_copy");
        let copied_toast = t("settings.controller_map.games.steam_copied");
        let how_to_label = t("settings.hud.steam.how_to_paste");

        let copy_snippet = snippet.clone();
        let copy_prefs = prefs.clone();
        let copy_profile_id = active_id.clone();
        let copy_profile_file = profile_file.clone();
        let copy_toast = copied_toast.clone();

        let guide_snippet: SharedString = snippet.clone().into();
        let guide_prefs = prefs.clone();
        let guide_profile_id = active_id;
        let guide_profile_file = profile_file;
        let guide_copy_label = copy_label.clone();
        let guide_copied = copied_toast;

        let header = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(StoreLogo::Steam.icon().small().text_color(muted_fg))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(fg)
                            .child(t("settings.controller_map.games.steam_title")),
                    )
                    .child(
                        Tag::secondary()
                            .xsmall()
                            .outline()
                            .child(t("settings.steam_bar.scope_global")),
                    )
                    .child(Tag::secondary().xsmall().outline().child(t_args(
                        "settings.controller_map.games.profile_for",
                        &[("controller", badge_label.as_str())],
                    )))
                    .when_some(hud_badge, |row, hud_tag| {
                        row.child(Tag::primary().xsmall().outline().child(hud_tag))
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("controller-steam-copy")
                            .debug_selector(|| "controller-steam-copy".into())
                            .primary()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Copy)
                            .label(copy_label)
                            .on_click(move |_, window, cx| {
                                let _ = copy_prefs
                                    .write_profile_file(&copy_profile_id, &copy_profile_file);
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    copy_snippet.clone(),
                                ));
                                window.push_notification(
                                    Notification::success(copy_toast.clone()),
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("controller-steam-how-to")
                            .outline()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::CircleQuestionMark)
                            .label(how_to_label)
                            .on_click(move |_, window, cx| {
                                let _ = guide_prefs
                                    .write_profile_file(&guide_profile_id, &guide_profile_file);
                                crate::hud::steam_guide::open_steam_launch_guide_dialog(
                                    None,
                                    guide_snippet.clone(),
                                    None,
                                    guide_copy_label.clone(),
                                    guide_copied.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    ),
            );

        let full_tip: SharedString = snippet.clone().into();
        let body = div()
            .id("controller-steam-snippet")
            .debug_selector(|| "controller-steam-snippet".into())
            .w_full()
            .min_w_0()
            .px_2p5()
            .py_1()
            .rounded(radius)
            .bg(muted_bg)
            .border_1()
            .border_color(primary.opacity(0.45))
            .text_xs()
            .font_family(mono_font)
            .text_color(fg)
            .truncate()
            .tooltip(move |window, cx| Tooltip::new(full_tip.clone()).build(window, cx))
            .child(snippet);

        v_flex()
            .w_full()
            .min_w_0()
            .gap_1p5()
            .px_3()
            .py_2()
            .rounded(radius_lg)
            .bg(bg.opacity(0.45))
            .border_1()
            .border_color(border)
            .child(header)
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.steam_bar.scope_global_note")),
            )
            .child(body)
            .into_any_element()
    }
}
