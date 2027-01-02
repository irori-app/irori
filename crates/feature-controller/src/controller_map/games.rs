//! "In games" tab helpers for [`ButtonMapPanel`]: global enable switch, named
//! button remap profile toolbar, and Steam Launch Options card.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_core::Paths;
use irori_services::steam_launch_compose::{
    SteamLaunchFeature, SteamLaunchScope, compose_steam_launch_for_settings,
};
use irori_settings_schema::controller_prefs::{
    ControllerPrefs, DEFAULT_GAME_PROFILE_ID, GameRemapPreset, steam_env_prefix_for_profile_file,
};
use irori_ui::components::{CapsuleBtnVariant, StoreLogo};
use irori_ui::gamepad::{ControllerInfo, UinputStatus};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, capsule_input_shell, label_with_tooltip, neutral_pill_tag, semantic_pill_tag,
};

use super::{
    ButtonMapPanel, CapBtnExt as _, ProfileNameMode, btn_ic, capsule_dropdown, menu_choice,
    panel_card, row, row_between, txt_xs, wrap_row, write_profile_file_async,
};

pub(crate) fn games_enable_hint(enabled: bool, is_windows: bool) -> SharedString {
    let base = t(if enabled {
        "settings.controller_map.games.per_game_hint"
    } else {
        "settings.controller_map.games.disabled_note"
    });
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

fn panel_menu_item(
    view: &gpui_kit::WeakEntity<ButtonMapPanel>,
    key: &'static str,
    icon: IconName,
    action: impl Fn(&mut ButtonMapPanel, &mut Window, &mut Context<ButtonMapPanel>) + 'static,
) -> PopupMenuItem {
    let v = view.clone();
    PopupMenuItem::new(t(key))
        .icon(icon)
        .on_click(move |_, w, cx| {
            let _ = v.update(cx, |this, cx| action(this, w, cx));
        })
}

fn flush_steam_profile(ctx: &(ControllerPrefs, String, PathBuf), reason: &'static str, cx: &App) {
    write_profile_file_async(ctx.0.clone(), ctx.1.clone(), ctx.2.clone(), reason, cx);
}

impl ButtonMapPanel {
    fn new_profile_items(
        mut menu: PopupMenu,
        new_view: &gpui_kit::WeakEntity<ButtonMapPanel>,
    ) -> PopupMenu {
        menu = menu.item(panel_menu_item(
            new_view,
            "settings.controller_map.games.preset_blank",
            IconName::Plus,
            |this, w, cx| this.open_profile_create(None, w, cx),
        ));
        menu = menu.separator();
        for (preset, key) in [
            (
                GameRemapPreset::NintendoSwap,
                "settings.controller_map.games.preset_nintendo",
            ),
            (
                GameRemapPreset::Souls,
                "settings.controller_map.games.preset_souls",
            ),
            (
                GameRemapPreset::BumperJumper,
                "settings.controller_map.games.preset_bumper_jumper",
            ),
        ] {
            menu = menu.item(panel_menu_item(
                new_view,
                key,
                IconName::Gamepad2,
                move |this, w, cx| this.create_profile_from_preset(preset, w, cx),
            ));
        }
        menu
    }

    fn render_profile_scope_badge(&self, cx: &App) -> AnyElement {
        let usage_games = self.profile_usage_games.clone();
        if usage_games.is_empty() {
            let tip = t("settings.controller_map.games.scope_global_tip");
            return div()
                .id("controller-profile-scope-pill")
                .debug_selector(|| "controller-profile-scope-pill".into())
                .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                .child(neutral_pill_tag(
                    t("settings.controller_map.games.scope_global_pill"),
                    cx,
                ))
                .into_any_element();
        }
        let count = usage_games.len();
        let label = if count == 1 {
            t_args(
                "settings.controller_map.games.used_by_one",
                &[("count", "1")],
            )
        } else {
            t_args(
                "settings.controller_map.games.used_by_other",
                &[("count", &count.to_string())],
            )
        };
        capsule_dropdown("controller-profile-games-using", Size::XSmall)
            .debug_selector(|| "controller-profile-games-using".into())
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                for (game_id, title) in &usage_games {
                    let target_id = game_id.clone();
                    menu = menu.item(
                        PopupMenuItem::new(SharedString::from(title.clone()))
                            .icon(IconName::Gamepad2)
                            .on_click(move |_, _, cx| {
                                irori_ui::navigate(
                                    irori_ui::Route::GameSettings(
                                        target_id.clone(),
                                        "launch".into(),
                                    ),
                                    cx,
                                );
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn native_options(
        &self,
        prefs: &ControllerPrefs,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let enabled = prefs.game_remap_enabled;
        let win_badge = cfg!(windows).then(|| {
            let tip = t("settings.controller_map.games.windows_sdl_note");
            div()
                .id("ctrl-games-windows-sdl")
                .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                .child(neutral_pill_tag(
                    t("settings.controller_map.games.windows_sdl_badge"),
                    cx,
                ))
        });

        let enable_group = wrap_row()
            .gap_2p5()
            .child(
                Switch::new("controller-games-enabled")
                    .checked(enabled)
                    .on_click(
                        cx.listener(|this, on: &bool, _, cx| this.set_game_remap_enabled(*on, cx)),
                    ),
            )
            .child(label_with_tooltip(
                t(
                    if matches!(prefs.universal.mode.as_str(), "external" | "auto") {
                        "settings.controller_map.universal.fallback"
                    } else {
                        "settings.controller_map.games.enable"
                    },
                ),
                Some((
                    SharedString::new_static("ctrl-games-hint"),
                    games_enable_hint(enabled, cfg!(windows)),
                )),
                c.muted,
            ))
            .children(win_badge);

        row_between()
            .flex_wrap()
            .gap_2()
            .child(enable_group)
            .child(self.render_profile_scope_badge(cx))
            .into_any_element()
    }
    pub(super) fn native_profile(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let active_id = prefs.active_game_profile_id().to_owned();
        let active_name = Self::active_profile_display_name(prefs);
        let is_custom = active_id != DEFAULT_GAME_PROFILE_ID;
        let ctrl_key = pad.identity().profile_key();
        let has_remaps = prefs.profile_has_remaps(&active_id, &ctrl_key);
        let (view, menu_view) = (cx.entity().downgrade(), cx.entity().downgrade());
        let choices: Vec<_> = std::iter::once((
            DEFAULT_GAME_PROFILE_ID.to_owned(),
            t("settings.controller_map.games.profile_default"),
        ))
        .chain(
            prefs
                .game_profiles
                .iter()
                .map(|p| (p.id.clone(), SharedString::from(p.name.clone()))),
        )
        .collect();
        let cur_id = active_id.clone();

        let profile_dropdown = capsule_dropdown("controller-game-profile-select", Size::Small)
            .debug_selector(|| "controller-game-profile-select".into())
            .max_w(rems(17.))
            .min_w_0()
            .tooltip(active_name.clone())
            .label(active_name.clone())
            .dropdown_menu(move |mut menu, _, _| {
                for (id, label) in &choices {
                    let (v, id_c) = (view.clone(), id.clone());
                    menu = menu.item(menu_choice(label.clone(), *id == cur_id, move |cx| {
                        let _ = v.update(cx, |this, cx| {
                            this.select_game_profile(Some(id_c.clone()), cx)
                        });
                    }));
                }
                menu
            });

        let (m_id, m_name, m_key) = (active_id, active_name, ctrl_key);
        let overflow_menu = Button::new("controller-profile-more")
            .debug_selector(|| "controller-profile-more".into())
            .ghost()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Ellipsis)
            .tooltip(t("game.hero.more_actions"))
            .accessibility_label(t("game.hero.more_actions"))
            .dropdown_menu(move |mut menu, w, cx| {
                let create = menu_view.clone();
                menu = menu.submenu(
                    t("settings.controller_map.games.profile_new"),
                    w,
                    cx,
                    move |menu, _, _| Self::new_profile_items(menu, &create),
                );
                let src = m_id.clone();
                menu = menu.item(panel_menu_item(
                    &menu_view,
                    "settings.controller_map.games.profile_duplicate",
                    IconName::Copy,
                    move |this, w, cx| {
                        this.open_profile_create(Some(src.clone()), w, cx);
                    },
                ));
                if is_custom {
                    let (rid, rcur) = (m_id.clone(), m_name.to_string());
                    menu = menu.item(panel_menu_item(
                        &menu_view,
                        "settings.controller_map.games.profile_rename",
                        IconName::Pencil,
                        move |this, w, cx| {
                            this.open_profile_rename(rid.clone(), rcur.clone(), w, cx);
                        },
                    ));
                }
                if has_remaps {
                    let (id_r, name_r, key_r) = (m_id.clone(), m_name.clone(), m_key.clone());
                    menu = menu.item(panel_menu_item(
                        &menu_view,
                        "settings.controller_map.games.reset",
                        IconName::RotateCcw,
                        move |this, w, cx| {
                            let mut next = ButtonMapPanel::prefs(cx);
                            next.clear_game_profile(&id_r, &key_r);
                            ButtonMapPanel::save(next, cx);
                            this.stop_editing(cx);
                            w.push_notification(
                                Notification::info(t_args(
                                    "settings.controller_map.games.profile_reset_toast",
                                    &[("profile", name_r.as_ref())],
                                )),
                                cx,
                            );
                        },
                    ));
                }
                if is_custom {
                    menu = menu.separator().item(panel_menu_item(
                        &menu_view,
                        "settings.controller_map.games.profile_delete",
                        IconName::Trash,
                        |this, w, cx| this.confirm_delete_active_game_profile(w, cx),
                    ));
                }
                menu
            });

        let fallback = super::universal::external(&prefs.universal);
        let edit = (fallback || prefs.universal.mode == "off").then(|| self.edit_native_action(cx));
        let profile_actions = wrap_row()
            .gap_1()
            .min_w_0()
            .child(profile_dropdown)
            .children(edit)
            .child(overflow_menu);

        let editor = self.profile_name_mode.as_ref().map(|mode| {
            let key = match mode {
                ProfileNameMode::Create { .. } => "settings.controller_map.games.profile_create",
                ProfileNameMode::Rename { .. } => "settings.controller_map.games.profile_save_name",
            };
            row()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(c.primary.opacity(0.3))
                .gap_2()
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
                .child(btn_ic(
                    "controller-profile-name-save",
                    CapsuleBtnVariant::Primary,
                    Size::Small,
                    IconName::Check,
                    Some(t(key)),
                    cx.listener(|this, _, w, cx| this.commit_profile_name(w, cx)),
                ))
                .child(btn_ic(
                    "controller-profile-name-cancel",
                    CapsuleBtnVariant::Ghost,
                    Size::Small,
                    IconName::X,
                    Some(t("settings.common.cancel")),
                    cx.listener(|this, _, _, cx| this.cancel_profile_name(cx)),
                ))
        });

        super::col()
            .gap_2()
            .child(super::universal::setting_line(
                t(if fallback {
                    "settings.controller_map.universal.backup_profile"
                } else {
                    "settings.controller_map.games.profile_label"
                }),
                profile_actions,
                cx,
            ))
            .children(editor)
            .into_any_element()
    }

    pub(super) fn render_games_extras(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut cards = Vec::new();
        if prefs.profile_has_remaps(
            prefs.active_game_profile_id(),
            &pad.identity().profile_key(),
        ) {
            cards.push(self.render_steam_launch_card(prefs, pad, cx));
        }
        if let Some(vpad) = self.render_virtual_pad_card(prefs, cx) {
            cards.push(vpad);
        }
        #[cfg(feature = "steam-controller")]
        cards.push(self.render_steam_controller_card(cx));
        cards.push(self.render_dsu_motion_card(prefs, cx));
        cards
    }

    pub(super) fn render_virtual_pad_card(
        &self,
        prefs: &ControllerPrefs,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let c = UiColors::of(cx);
        let enabled = prefs.virtual_xbox_pad;
        let diagnostic = match &self.uinput_status {
            UinputStatus::Available | UinputStatus::Unsupported => None,
            UinputStatus::MissingDevice => {
                Some(t("settings.controller_map.games.virtual_pad_missing"))
            }
            UinputStatus::PermissionDenied { .. } => {
                Some(t("settings.controller_map.games.virtual_pad_denied"))
            }
        };
        let status_badge = match &self.uinput_status {
            UinputStatus::Available => Some(neutral_pill_tag(
                t("settings.controller_map.games.virtual_pad_ready"),
                cx,
            )),
            UinputStatus::MissingDevice | UinputStatus::PermissionDenied { .. } => {
                Some(neutral_pill_tag(
                    t("settings.controller_map.games.virtual_pad_setup_needed"),
                    cx,
                ))
            }
            UinputStatus::Unsupported => None,
        };
        let diag_banner = diagnostic.map(|msg| {
            div()
                .id("controller-virtual-pad-uinput-diag")
                .debug_selector(|| "controller-virtual-pad-uinput-diag".into())
                .w_full()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().warning.opacity(0.45))
                .bg(cx.theme().warning.opacity(0.08))
                .px_2p5()
                .py_2()
                .child(txt_xs(msg, c.fg))
        });

        Some(
            panel_card(cx)
                .gap_2()
                .p_3()
                .child(
                    row_between()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            wrap_row()
                                .gap_2p5()
                                .child(
                                    Switch::new("controller-virtual-xbox-pad")
                                        .checked(enabled)
                                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                                            this.set_virtual_xbox_pad(*on, cx);
                                        })),
                                )
                                .child(label_with_tooltip(
                                    t("settings.controller_map.games.virtual_pad_label"),
                                    Some((
                                        SharedString::new_static("ctrl-virtual-pad-hint"),
                                        t("settings.controller_map.games.virtual_pad_help"),
                                    )),
                                    c.muted,
                                )),
                        )
                        .children(status_badge),
                )
                .children(diag_banner)
                .into_any_element(),
        )
    }

    pub(super) fn render_dsu_motion_card(
        &self,
        prefs: &ControllerPrefs,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let enabled = prefs.dsu_server_enabled;
        let status = irori_ui::backend(cx).dsu_status();
        let status_text = if status.running {
            t_args(
                "settings.controller_map.games.dsu_status_active",
                &[
                    ("port", &status.port.to_string()),
                    ("slots", &status.imu_slots.to_string()),
                ],
            )
        } else if status.error.is_some() {
            t_args(
                "settings.controller_map.games.dsu_status_error",
                &[("port", &status.port.to_string())],
            )
        } else {
            t_args(
                "settings.controller_map.games.dsu_status_off",
                &[("port", &prefs.effective_dsu_port().to_string())],
            )
        };
        let configure_btn = btn_ic(
            "controller-dsu-configure-emulators",
            CapsuleBtnVariant::Outline,
            Size::Small,
            IconName::SlidersHorizontal,
            Some(t("settings.controller_map.games.dsu_configure_btn")),
            cx.listener(|this, _, w, cx| this.configure_dsu_emulators(w, cx)),
        );
        panel_card(cx)
            .gap_2()
            .p_3()
            .child(
                row_between()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        wrap_row()
                            .gap_2p5()
                            .child(
                                Switch::new("controller-dsu-server-enabled")
                                    .checked(enabled)
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        this.set_dsu_server_enabled(*on, cx);
                                    })),
                            )
                            .child(label_with_tooltip(
                                t("settings.controller_map.games.dsu_label"),
                                Some((
                                    SharedString::new_static("ctrl-dsu-hint"),
                                    t("settings.controller_map.games.dsu_help"),
                                )),
                                c.muted,
                            )),
                    )
                    .child(
                        wrap_row()
                            .gap_2()
                            .child(neutral_pill_tag(status_text, cx))
                            .child(configure_btn),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_steam_launch_card(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
        let active_id = prefs.active_game_profile_id().to_owned();
        let profile_file = Paths::get().controller_profile_file(&active_id);
        let ctrl_prefix = steam_env_prefix_for_profile_file(&profile_file);

        let mut app = (*models(cx).settings.read(cx).app).clone();
        app.controller = prefs.clone();
        app.controller.game_remap_enabled = true;
        let comp = compose_steam_launch_for_settings(
            &app,
            &app.game,
            &SteamLaunchScope::Global,
            self.has_mangohud_bin,
            irori_ui_dialogs::perf::steam_launch_bar::cached_mako_bin(),
            &[],
        );
        let extras: Vec<_> = comp
            .features
            .iter()
            .filter(|f| !matches!(f, SteamLaunchFeature::Controller(_)))
            .map(irori_ui_dialogs::perf::steam_launch_bar::feature_badge_label)
            .collect();
        let hud_badge = (!extras.is_empty()).then(|| SharedString::from(extras.join(" · ")));
        let snippet = comp
            .command
            .unwrap_or_else(|| format!("{ctrl_prefix} %command%"));

        let badge_label = format!(
            "{} · {}",
            Self::active_profile_display_name(prefs),
            pad.name
        );
        let (copy_lbl, copied_toast) = (
            t("settings.controller_map.games.steam_copy"),
            t("settings.controller_map.games.steam_copied"),
        );
        let write_ctx = Rc::new((prefs.clone(), active_id, profile_file));

        let (wc, cs, ct) = (Rc::clone(&write_ctx), snippet.clone(), copied_toast.clone());
        let copy_btn = btn_ic(
            "controller-steam-copy",
            CapsuleBtnVariant::Outline,
            Size::XSmall,
            IconName::Copy,
            Some(copy_lbl.clone()),
            move |_, w, cx| {
                flush_steam_profile(
                    &wc,
                    "failed to write controller profile file before copying Steam launch options",
                    cx,
                );
                cx.write_to_clipboard(ClipboardItem::new_string(cs.clone()));
                w.push_notification(Notification::success(ct.clone()), cx);
            },
        )
        .dbg("controller-steam-copy");

        let expanded = self.steam_bar_open;
        let mut toggle_btn = btn_ic(
            "controller-steam-toggle",
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            if expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            },
            None,
            cx.listener(|this, _, _, cx| {
                this.steam_bar_open = !this.steam_bar_open;
                cx.notify();
            }),
        );
        toggle_btn.a11y_label = Some(t("settings.controller_map.games.steam_title"));

        let title_cluster = wrap_row()
            .min_w_0()
            .gap_1p5()
            .child(StoreLogo::Steam.icon().small().text_color(c.muted))
            .child(label_with_tooltip(
                t("settings.controller_map.games.steam_title"),
                Some((
                    SharedString::new_static("ctrl-steam-note"),
                    t("settings.steam_bar.scope_global_note"),
                )),
                c.muted,
            ))
            .child(neutral_pill_tag(t("settings.steam_bar.scope_global"), cx))
            .child(neutral_pill_tag(
                t_args(
                    "settings.controller_map.games.profile_for",
                    &[("controller", badge_label.as_str())],
                ),
                cx,
            ))
            .when_some(hud_badge, |r, tag| {
                r.child(semantic_pill_tag(tag, c.primary, cx))
            });

        let header = row_between()
            .flex_wrap()
            .gap_2()
            .child(title_cluster)
            .child(row().gap_1p5().child(copy_btn).child(toggle_btn));

        let full_tip: SharedString = snippet.clone().into();
        let guide_snippet = full_tip.clone();
        let body = surface_inset(cx)
            .id("controller-steam-snippet")
            .debug_selector(|| "controller-steam-snippet".into())
            .w_full()
            .min_w_0()
            .px_2p5()
            .py_1p5()
            .text_xs()
            .font_family(mono)
            .text_color(c.fg)
            .truncate()
            .tooltip(move |w, cx| irori_ui::tooltip::plain(full_tip.clone(), w, cx))
            .child(snippet);

        let how_to = btn_ic(
            "controller-steam-how-to",
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            IconName::CircleQuestionMark,
            Some(t("settings.hud.steam.how_to_paste")),
            move |_, w, cx| {
                flush_steam_profile(
                    &write_ctx,
                    "failed to write controller profile file before opening Steam launch guide",
                    cx,
                );
                irori_ui_dialogs::perf::open_steam_launch_guide_dialog(
                    None,
                    guide_snippet.clone(),
                    None,
                    copy_lbl.clone(),
                    copied_toast.clone(),
                    w,
                    cx,
                );
            },
        );

        panel_card(cx)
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
                        .border_color(c.hairline)
                        .gap_1p5()
                        .child(body)
                        .child(h_flex().justify_end().child(how_to)),
                )
            })
            .into_any_element()
    }
}
