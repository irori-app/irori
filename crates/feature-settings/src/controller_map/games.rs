//! "In games" tab helpers for [`ButtonMapPanel`]: global enable switch, named
//! button remap profile toolbar, and Steam Launch Options card (combining
//! `SDL_GAMECONTROLLERCONFIG_FILE` with MangoHud / Metal HUD automatically).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_bigpicture::gamepad::ControllerInfo;
use irori_core::Paths;
use irori_core::controller_prefs::{
    ControllerPrefs, DEFAULT_GAME_PROFILE_ID, steam_env_prefix_for_profile_file,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::surface::{hairline_color, surface_inset};

use crate::widgets::{
    CAPSULE_RADIUS, capsule_input_shell, group_panel, label_with_tooltip, neutral_pill_tag,
    plain_tooltip, semantic_pill_tag,
};

use super::{ButtonMapPanel, ProfileNameMode, write_profile_file_async};

/// Tooltip text for the `In-game remaps` enable switch; on Windows it explains
/// that remapping relies on `SDL_GAMECONTROLLERCONFIG` and does not intercept
/// native games reading XInput or DirectInput directly.
pub(crate) fn games_enable_hint(enabled: bool, is_windows: bool) -> SharedString {
    let base = if enabled {
        t("settings.controller_map.games.per_game_hint")
    } else {
        t("settings.controller_map.games.disabled_note")
    };
    if is_windows {
        format!(
            "{base} {}",
            t("settings.controller_map.games.windows_sdl_note")
        )
        .into()
    } else {
        base
    }
}

impl ButtonMapPanel {
    pub(super) fn render_games_toolbar(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted_fg, primary) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.primary)
        };

        let enabled = prefs.game_remap_enabled;
        let active_id = prefs.active_game_profile_id().to_owned();
        let active_name = Self::active_profile_display_name(prefs);
        let is_custom_profile = active_id != DEFAULT_GAME_PROFILE_ID;
        let controller_key = pad.identity().profile_key();
        let has_remaps = prefs.profile_has_remaps(&active_id, &controller_key);
        let hint_text = games_enable_hint(enabled, cfg!(windows));
        let windows_sdl_badge = cfg!(windows).then(|| {
            let tip = t("settings.controller_map.games.windows_sdl_note");
            div()
                .id("ctrl-games-windows-sdl")
                .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                .child(neutral_pill_tag(
                    t("settings.controller_map.games.windows_sdl_badge"),
                    cx,
                ))
        });

        let enable_group = h_flex()
            .gap_2p5()
            .items_center()
            .flex_wrap()
            .child(
                Switch::new("controller-games-enabled")
                    .checked(enabled)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.set_game_remap_enabled(*checked, cx);
                    })),
            )
            .child(label_with_tooltip(
                t("settings.controller_map.games.enable"),
                Some((SharedString::new_static("ctrl-games-hint"), hint_text)),
                muted_fg,
            ))
            .children(windows_sdl_badge);

        let panel_view = cx.entity().downgrade();
        let menu_view = cx.entity().downgrade();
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
            .rounded(CAPSULE_RADIUS)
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

        let overflow_menu = Button::new("controller-profile-more")
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Ellipsis)
            .tooltip(t("settings.controller_map.games.profile_label"))
            .accessibility_label(t("settings.controller_map.games.profile_label"))
            .dropdown_menu(move |mut menu, _, _| {
                let v_dup = menu_view.clone();
                let src = clone_src.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("settings.controller_map.games.profile_duplicate"))
                        .icon(IconName::Copy)
                        .on_click(move |_, window, cx| {
                            let _ = v_dup.update(cx, |this, cx| {
                                this.open_profile_create(Some(src.clone()), window, cx);
                            });
                        }),
                );
                if is_custom_profile {
                    let v_ren = menu_view.clone();
                    let rid = rename_id.clone();
                    let rcur = rename_current.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("settings.controller_map.games.profile_rename"))
                            .icon(IconName::Pencil)
                            .on_click(move |_, window, cx| {
                                let _ = v_ren.update(cx, |this, cx| {
                                    this.open_profile_rename(rid.clone(), rcur.clone(), window, cx);
                                });
                            }),
                    );
                }
                if has_remaps {
                    let v_rst = menu_view.clone();
                    let id_r = reset_id.clone();
                    let name_r = reset_name.clone();
                    let key_r = reset_key.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("settings.controller_map.games.reset"))
                            .icon(IconName::RotateCcw)
                            .on_click(move |_, window, cx| {
                                let _ = v_rst.update(cx, |this, cx| {
                                    let mut next = ButtonMapPanel::prefs(cx);
                                    next.clear_game_profile(&id_r, &key_r);
                                    ButtonMapPanel::save(next, cx);
                                    this.stop_editing(cx);
                                    window.push_notification(
                                        Notification::info(t_args(
                                            "settings.controller_map.games.profile_reset_toast",
                                            &[("profile", name_r.as_ref())],
                                        )),
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                if is_custom_profile {
                    let v_del = menu_view.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new(t("settings.controller_map.games.profile_delete"))
                            .icon(IconName::Trash)
                            .on_click(move |_, window, cx| {
                                let _ = v_del.update(cx, |this, cx| {
                                    this.confirm_delete_active_game_profile(window, cx);
                                });
                            }),
                    );
                }
                menu
            });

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
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Plus)
                    .label(t("settings.controller_map.games.profile_new"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_profile_create(None, window, cx);
                    })),
            )
            .child(overflow_menu);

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
                    capsule_input_shell(cx)
                        .flex_1()
                        .min_w(rems(12.0))
                        .max_w(rems(24.0))
                        .child(
                            Input::new(&self.profile_name_input)
                                .appearance(false)
                                .small(),
                        ),
                )
                .child(
                    Button::new("controller-profile-name-save")
                        .primary()
                        .small()
                        .rounded(CAPSULE_RADIUS)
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
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::X)
                        .label(t("settings.common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_profile_name(cx);
                        })),
                )
        });

        group_panel(cx)
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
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
            .into_any_element()
    }

    pub(super) fn render_steam_launch_card(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted_fg, fg, primary, mono_font) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.foreground,
                theme.primary,
                theme.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let active_id = prefs.active_game_profile_id().to_owned();
        let profile_name = Self::active_profile_display_name(prefs);
        let paths = Paths::get();
        let profile_file = paths.controller_profile_file(&active_id);
        let ctrl_prefix = steam_env_prefix_for_profile_file(&profile_file);

        // Use the single canonical Steam Launch Options composer so Controller,
        // MangoHud / Metal HUD, MAKO / lsfg-vk / Smooth Motion, and vkBasalt
        // all combine identically across every screen in Irori. Force
        // `game_remap_enabled = true` on this local clone so copying Steam
        // Launch Options for a remapped profile still includes
        // `SDL_GAMECONTROLLERCONFIG_FILE` even when non-Steam global injection
        // is toggled off while MangoHud or another Steam feature is active.
        let mut app = (*models(cx).settings.read(cx).app).clone();
        app.controller = prefs.clone();
        app.controller.game_remap_enabled = true;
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

        let expanded = self.steam_bar_open;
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
                    .child(label_with_tooltip(
                        t("settings.controller_map.games.steam_title"),
                        Some((
                            SharedString::new_static("ctrl-steam-note"),
                            t("settings.steam_bar.scope_global_note"),
                        )),
                        muted_fg,
                    ))
                    .child(neutral_pill_tag(t("settings.steam_bar.scope_global"), cx))
                    .child(neutral_pill_tag(
                        t_args(
                            "settings.controller_map.games.profile_for",
                            &[("controller", badge_label.as_str())],
                        ),
                        cx,
                    ))
                    .when_some(hud_badge, |row, hud_tag| {
                        row.child(semantic_pill_tag(hud_tag, primary, cx))
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("controller-steam-copy")
                            .debug_selector(|| "controller-steam-copy".into())
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Copy)
                            .label(copy_label)
                            .on_click(move |_, window, cx| {
                                write_profile_file_async(
                                    copy_prefs.clone(),
                                    copy_profile_id.clone(),
                                    copy_profile_file.clone(),
                                    "failed to write controller profile file before copying Steam launch options",
                                    cx,
                                );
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
                        Button::new("controller-steam-toggle")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(if expanded {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            })
                            .accessibility_label(t("settings.controller_map.games.steam_title"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.steam_bar_open = !this.steam_bar_open;
                                cx.notify();
                            })),
                    ),
            );

        let full_tip: SharedString = snippet.clone().into();
        let body = surface_inset(cx)
            .id("controller-steam-snippet")
            .debug_selector(|| "controller-steam-snippet".into())
            .w_full()
            .min_w_0()
            .px_2p5()
            .py_1p5()
            .text_xs()
            .font_family(mono_font)
            .text_color(fg)
            .truncate()
            .tooltip(move |window, cx| plain_tooltip(full_tip.clone(), window, cx))
            .child(snippet);

        group_panel(cx)
            .min_w_0()
            .flex()
            .flex_col()
            .px_3()
            .py_2()
            .gap_2()
            .child(header)
            .when(expanded, |card| {
                card.child(
                    v_flex()
                        .w_full()
                        .pt_2()
                        .border_t_1()
                        .border_color(border)
                        .gap_1p5()
                        .child(body)
                        .child(
                            h_flex().justify_end().child(
                                Button::new("controller-steam-how-to")
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::CircleQuestionMark)
                                    .label(how_to_label)
                                    .on_click(move |_, window, cx| {
                                        write_profile_file_async(
                                            guide_prefs.clone(),
                                            guide_profile_id.clone(),
                                            guide_profile_file.clone(),
                                            "failed to write controller profile file before opening Steam launch guide",
                                            cx,
                                        );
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
                        ),
                )
            })
            .into_any_element()
    }
}
