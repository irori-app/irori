//! 10-foot Big Picture Installed Linux Apps overlay view, gamepad + OSK
//! controller, and batch-add workflow mounted through `QuickAccessDrawer`.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_core_io::desktop_apps::{DesktopAppsHostState, InstalledDesktopApp};
use irori_core_io::flatpak::FLATPAK_HOST_OVERRIDE_CMD;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload_port;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::desktop_apps::DesktopAppsOverlayState;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::osk::{OskKey, OskLayer, OskOutcome, OskState};
use irori_ui_bigpicture::osk_deck::{OskDeckProps, render_osk_deck};
use irori_ui_bigpicture::row_helpers::{
    bp_centered_overlay, bp_h_box, bp_muted, bp_selectable_style, bp_tag,
};
use irori_ui_bigpicture::tab_rail::bp_sheet_box;
use irori_ui_bigpicture::types::{Hint, Overlay};

use crate::quick_access::QuickAccessDrawer;

impl QuickAccessDrawer {
    fn existing_desktop_ids(cx: &App) -> HashSet<String> {
        sideload_port(cx)
            .map(|store| {
                store
                    .games()
                    .into_iter()
                    .filter_map(|g| g.desktop_entry_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn open_desktop_apps_overlay(&mut self, cx: &mut Context<Self>) {
        let existing = Self::existing_desktop_ids(cx);
        self.desktop_apps.reset_for_open(existing);
        self.host.set_overlay(Some(Overlay::DesktopApps), cx);
        self.host.emit_cue(Cue::MenuOpen, cx);
        self.refresh_desktop_apps_overlay(cx);
        cx.notify();
    }

    pub(crate) fn refresh_desktop_apps_overlay(&mut self, cx: &mut Context<Self>) {
        let store = sideload_port(cx);
        if irori_ui_bigpicture::is_test_mode() && store.is_none() {
            self.desktop_apps.loading = false;
            cx.notify();
            return;
        }
        self.desktop_apps.loading = true;
        self.desktop_apps.host_blocked = false;
        self.desktop_apps.error = None;
        self.desktop_apps.copied = false;
        self.desktop_apps.existing = Self::existing_desktop_ids(cx);
        cx.notify();

        let task = irori_ui::run(cx, async move {
            match store {
                Some(port) => port.list_desktop_apps().await,
                None => irori_core_io::desktop_apps::list_installed_apps().await,
            }
        });
        self._desktop_apps_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                this.desktop_apps.loading = false;
                match result {
                    Ok(DesktopAppsHostState::Ready(apps)) => {
                        let valid: HashSet<&str> =
                            apps.iter().map(|a| a.desktop_id.as_str()).collect();
                        this.desktop_apps
                            .selected
                            .retain(|id| valid.contains(id.as_str()));
                        this.desktop_apps.apps = apps;
                        this.desktop_apps.clamp_focus();
                    }
                    Ok(DesktopAppsHostState::HostSpawnBlocked) => {
                        this.desktop_apps.host_blocked = true;
                        this.desktop_apps.apps.clear();
                    }
                    Ok(DesktopAppsHostState::Unavailable) => {
                        this.desktop_apps.apps.clear();
                    }
                    Err(e) => {
                        this.desktop_apps.error = Some(format!("{e:#}").into());
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("desktop apps overlay closed before scan finished: {e:#}");
            }
        }));
    }

    pub(crate) fn confirm_desktop_apps_batch(&mut self, cx: &mut Context<Self>) {
        if self.desktop_apps.saving || self.desktop_apps.loading {
            return;
        }
        let chosen = self.desktop_apps.selected_apps();
        if chosen.is_empty() {
            return;
        }
        let Some(store) = sideload_port(cx) else {
            return;
        };
        let b = irori_ui::backend(cx);
        self.desktop_apps.saving = true;
        self.desktop_apps.error = None;
        cx.notify();

        let task = irori_ui::run(cx, async move {
            let mut added_ids = Vec::with_capacity(chosen.len());
            for app in chosen {
                match store
                    .add_app(DesktopAppsOverlayState::to_sideload_app(&app))
                    .await
                {
                    Ok(id) => added_ids.push(id),
                    Err(e) => tracing::warn!("adding desktop app {}: {e:#}", app.desktop_id),
                }
            }
            if !added_ids.is_empty() {
                b.metadata.start_artwork_fill(
                    added_ids.clone(),
                    irori_services::ArtworkFillKind::AutoNewGames,
                    false,
                );
            }
            Ok(added_ids.len())
        });
        self._desktop_apps_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                this.desktop_apps.saving = false;
                match result {
                    Ok(added) if added > 0 => {
                        this.host.emit_cue(Cue::Confirm, cx);
                        this.host.set_overlay(None, cx);
                    }
                    Ok(_) => {}
                    Err(e) => this.desktop_apps.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            }) {
                tracing::debug!("desktop apps overlay closed before batch add finished: {e:#}");
            }
        }));
    }

    fn apply_desktop_apps_osk_key(&mut self, key: OskKey, cx: &mut Context<Self>) {
        let Some(osk) = &mut self.desktop_apps.osk else {
            return;
        };
        match osk.activate_key(key, &mut self.desktop_apps.query) {
            OskOutcome::QueryChanged => {
                self.desktop_apps.clamp_focus();
                self.desktop_apps_scroll
                    .scroll_to_item(self.desktop_apps.ix);
                self.host.emit_cue(Cue::Move, cx);
            }
            OskOutcome::CloseToGrid => {
                self.desktop_apps.osk = None;
                self.host.emit_cue(Cue::Back, cx);
            }
            OskOutcome::LayerChanged | OskOutcome::Moved | OskOutcome::SpecialKey(_) => {
                self.host.emit_cue(Cue::Move, cx);
            }
            OskOutcome::None => {}
        }
        cx.notify();
    }

    pub(crate) fn handle_desktop_apps_input(
        &mut self,
        input: GamepadInput,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(osk) = &mut self.desktop_apps.osk {
            match osk.handle_input(input, &mut self.desktop_apps.query) {
                OskOutcome::QueryChanged => {
                    self.desktop_apps.clamp_focus();
                    self.desktop_apps_scroll
                        .scroll_to_item(self.desktop_apps.ix);
                    self.host.emit_cue(Cue::Move, cx);
                }
                OskOutcome::CloseToGrid => {
                    self.desktop_apps.osk = None;
                    self.host.emit_cue(Cue::Back, cx);
                }
                OskOutcome::Moved | OskOutcome::LayerChanged => {
                    self.host.emit_cue(Cue::Move, cx);
                }
                OskOutcome::SpecialKey(_) | OskOutcome::None => {}
            }
            cx.notify();
            return;
        }
        match input {
            GamepadInput::Up if self.desktop_apps.step(-1) => {
                self.desktop_apps_scroll
                    .scroll_to_item(self.desktop_apps.ix);
                self.host.emit_cue(Cue::Move, cx);
            }
            GamepadInput::Down if self.desktop_apps.step(1) => {
                self.desktop_apps_scroll
                    .scroll_to_item(self.desktop_apps.ix);
                self.host.emit_cue(Cue::Move, cx);
            }
            GamepadInput::Confirm => {
                if self.desktop_apps.host_blocked {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        FLATPAK_HOST_OVERRIDE_CMD.to_string(),
                    ));
                    self.desktop_apps.copied = true;
                    self.host.emit_cue(Cue::Confirm, cx);
                } else if !self.desktop_apps.loading
                    && !self.desktop_apps.saving
                    && self.desktop_apps.toggle_focused()
                {
                    self.host.emit_cue(Cue::Confirm, cx);
                }
            }
            GamepadInput::Alt => self.confirm_desktop_apps_batch(cx),
            GamepadInput::Search if !self.desktop_apps.host_blocked => {
                self.desktop_apps.osk = Some(OskState::for_locale());
                self.host.emit_cue(Cue::Tab, cx);
            }
            GamepadInput::PrevPage | GamepadInput::NextPage
                if !self.desktop_apps.loading && !self.desktop_apps.host_blocked =>
            {
                self.desktop_apps.toggle_show_all();
                self.desktop_apps_scroll
                    .scroll_to_item(self.desktop_apps.ix);
                self.host.emit_cue(Cue::Tab, cx);
            }
            GamepadInput::NextTrigger
                if !self.desktop_apps.loading && !self.desktop_apps.saving =>
            {
                self.refresh_desktop_apps_overlay(cx);
            }
            GamepadInput::Back => {
                if !self.desktop_apps.query.is_empty() {
                    self.desktop_apps.query.clear();
                    self.desktop_apps.clamp_focus();
                    self.host.emit_cue(Cue::Back, cx);
                } else {
                    self.host.set_overlay(None, cx);
                    self.host.emit_cue(Cue::Back, cx);
                }
            }
            GamepadInput::Menu => {
                self.host.set_overlay(None, cx);
                self.host.emit_cue(Cue::Back, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn desktop_apps_overlay_hints(&self) -> Vec<Hint> {
        use GamepadInput::*;
        let one = |k, key| (vec![k], t(key));
        let pair = |a, b, key| (vec![a, b], t(key));
        if let Some(osk) = &self.desktop_apps.osk {
            let layer_key = match osk.layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            };
            return vec![
                one(Confirm, "bigpicture.osk.type"),
                one(Alt, "bigpicture.osk.backspace"),
                one(Search, "bigpicture.osk.space"),
                pair(PrevPage, NextPage, layer_key),
                one(Back, "bigpicture.hint.done"),
            ];
        }
        if self.desktop_apps.host_blocked {
            return vec![
                one(Confirm, "bigpicture.desktop_apps.copy_cmd"),
                one(Back, "bigpicture.hint.close"),
            ];
        }
        let mut out = vec![one(Confirm, "bigpicture.desktop_apps.hint_toggle")];
        let count = self.desktop_apps.selected_count();
        if count > 0 {
            let lbl = if count == 1 {
                t("bigpicture.desktop_apps.add_one")
            } else {
                t_args(
                    "bigpicture.desktop_apps.add_other",
                    &[("count", &count.to_string())],
                )
            };
            out.push((vec![Alt], lbl));
        }
        out.push(one(Search, "bigpicture.hint.search"));
        out.push(pair(
            PrevPage,
            NextPage,
            if self.desktop_apps.show_all {
                "bigpicture.desktop_apps.filter_games"
            } else {
                "bigpicture.desktop_apps.filter_all"
            },
        ));
        out.push(one(NextTrigger, "bigpicture.desktop_apps.hint_refresh"));
        out.push(one(
            Back,
            if self.desktop_apps.query.is_empty() {
                "bigpicture.hint.close"
            } else {
                "bigpicture.osk.clear"
            },
        ));
        out
    }

    fn render_desktop_app_row(
        &self,
        vis_ix: usize,
        app: &InstalledDesktopApp,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let in_library = self.desktop_apps.existing.contains(&app.desktop_id);
        let checked = !in_library && self.desktop_apps.selected.contains(&app.desktop_id);
        let id_click = app.desktop_id.clone();
        let subtitle: SharedString = if app.exec_args.is_empty() {
            app.exec_program.clone().into()
        } else {
            format!("{} {}", app.exec_program, app.exec_args.join(" ")).into()
        };
        let check_icon = if checked || in_library {
            IconName::CircleCheck
        } else {
            IconName::Circle
        };
        let check_color = if focused {
            c.primary_foreground
        } else if in_library {
            c.muted_foreground
        } else if checked {
            c.primary
        } else {
            c.muted_foreground
        };
        let sub_color = if focused {
            c.primary_foreground.opacity(0.8)
        } else {
            c.muted_foreground
        };

        bp_selectable_style(
            h_flex()
                .id(ElementId::Name(format!("bp-desktop-app-{vis_ix}").into()))
                .role(Role::MenuItem)
                .aria_label(app.name.clone())
                .aria_selected(focused)
                .when(focused, |d| d.aria_active_descendant())
                .w_full()
                .min_h(rems(3.2))
                .py_2()
                .px_4()
                .gap_3()
                .items_center()
                .rounded(rems(0.8))
                .border_1()
                .cursor_pointer(),
            focused,
            false,
            c,
        )
        .child(
            Icon::new(check_icon)
                .small()
                .flex_shrink_0()
                .text_color(check_color),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .text_base()
                                .font_semibold()
                                .truncate()
                                .child(app.name.clone()),
                        )
                        .when(in_library, |r| {
                            r.child(
                                bp_tag(
                                    t("bigpicture.desktop_apps.in_library"),
                                    c.primary.opacity(0.2),
                                    if focused {
                                        c.primary_foreground
                                    } else {
                                        c.primary
                                    },
                                )
                                .flex_shrink_0(),
                            )
                        })
                        .when(app.terminal, |r| {
                            r.child(
                                bp_tag(
                                    t("bigpicture.desktop_apps.terminal_badge"),
                                    c.foreground.opacity(0.1),
                                    sub_color,
                                )
                                .flex_shrink_0(),
                            )
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(sub_color)
                        .truncate()
                        .child(subtitle),
                ),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.desktop_apps.ix = vis_ix;
            if this.desktop_apps.toggle_id(&id_click) {
                this.host.emit_cue(Cue::Confirm, cx);
            }
            cx.notify();
        }))
        .into_any_element()
    }

    fn render_desktop_apps_header(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let selected_count = self.desktop_apps.selected_count();
        let filter_label = t(if self.desktop_apps.show_all {
            "bigpicture.desktop_apps.filter_all"
        } else {
            "bigpicture.desktop_apps.filter_games"
        });
        let count_pill = (selected_count > 0).then(|| {
            let lbl = if selected_count == 1 {
                t("bigpicture.desktop_apps.add_one")
            } else {
                t_args(
                    "bigpicture.desktop_apps.add_other",
                    &[("count", &selected_count.to_string())],
                )
            };
            div()
                .id("bp-desktop-apps-add")
                .role(Role::Button)
                .aria_label(lbl.clone())
                .flex_shrink_0()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_desktop_apps_batch(cx);
                }))
                .child(bp_tag(lbl, c.primary, c.primary_foreground))
        });

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_2xl()
                    .font_extrabold()
                    .truncate()
                    .child(t("bigpicture.desktop_apps.title")),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .when(!self.desktop_apps.query.is_empty(), |r| {
                        r.child(
                            bp_h_box(0.5, c.primary.opacity(0.18), c.primary.opacity(0.45))
                                .px_2p5()
                                .py_1()
                                .gap_1p5()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(Icon::new(IconName::Search).xsmall())
                                .child(self.desktop_apps.query.clone()),
                        )
                    })
                    .child(
                        bp_tag(
                            filter_label,
                            c.foreground.opacity(0.1),
                            c.foreground.opacity(0.88),
                        )
                        .flex_shrink_0(),
                    )
                    .children(count_pill),
            )
            .into_any_element()
    }

    fn render_desktop_apps_body(
        &self,
        visible: &[usize],
        list_max_h: f32,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.desktop_apps.loading {
            return h_flex()
                .w_full()
                .py_6()
                .justify_center()
                .items_center()
                .gap_3()
                .child(Spinner::new())
                .child(bp_muted(t("bigpicture.desktop_apps.loading"), c))
                .into_any_element();
        }
        if self.desktop_apps.host_blocked {
            return v_flex()
                .w_full()
                .gap_3()
                .p_4()
                .rounded(rems(0.8))
                .bg(c.foreground.opacity(0.06))
                .border_1()
                .border_color(c.border)
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .child(t("bigpicture.desktop_apps.host_blocked_title")),
                )
                .child(bp_muted(t("bigpicture.desktop_apps.host_blocked_body"), c))
                .child(
                    div()
                        .w_full()
                        .p_3()
                        .rounded(rems(0.5))
                        .bg(c.background.opacity(0.75))
                        .text_xs()
                        .truncate()
                        .child(FLATPAK_HOST_OVERRIDE_CMD),
                )
                .when(self.desktop_apps.copied, |col| {
                    col.child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.primary)
                            .child(t("bigpicture.desktop_apps.copied")),
                    )
                })
                .into_any_element();
        }
        if let Some(err) = &self.desktop_apps.error {
            return bp_muted(err.clone(), c).py_4().into_any_element();
        }
        if visible.is_empty() {
            let msg = if self.desktop_apps.apps.is_empty() {
                t("bigpicture.desktop_apps.empty")
            } else if !self.desktop_apps.show_all && self.desktop_apps.query.is_empty() {
                t("bigpicture.desktop_apps.no_games")
            } else {
                t("bigpicture.desktop_apps.no_match")
            };
            return bp_muted(msg, c).py_6().into_any_element();
        }
        let focused_ix = self.desktop_apps.ix.min(visible.len().saturating_sub(1));
        let rows: Vec<AnyElement> = visible
            .iter()
            .enumerate()
            .filter_map(|(vis_ix, &app_idx)| {
                let app = self.desktop_apps.apps.get(app_idx)?;
                Some(self.render_desktop_app_row(vis_ix, app, vis_ix == focused_ix, c, cx))
            })
            .collect();
        v_flex()
            .id("bp-desktop-apps-list")
            .w_full()
            .gap_2()
            .max_h(rems(list_max_h))
            .overflow_y_scroll()
            .track_scroll(&self.desktop_apps_scroll)
            .children(rows)
            .into_any_element()
    }

    pub(crate) fn render_desktop_apps_overlay(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = 48.0_f32.min(m.width - 2.0 * m.gutter);
        let visible = self.desktop_apps.filtered_indices();
        let list_max_h = if self.desktop_apps.osk.is_some() {
            (m.height - 26.0).clamp(9.0, 16.0)
        } else {
            (m.height - 15.0).clamp(14.0, 28.0)
        };
        let sheet = bp_sheet_box(
            "bp-desktop-apps",
            Role::Dialog,
            t("bigpicture.desktop_apps.title"),
            width,
            width,
            c,
        )
        .p_6()
        .gap_4()
        .rounded_xl()
        .child(self.render_desktop_apps_header(c, cx))
        .child(self.render_desktop_apps_body(&visible, list_max_h, c, cx));

        let centered = bp_centered_overlay("bp-desktop-apps-in", sheet.into_any_element());
        if let Some(osk) = self.desktop_apps.osk {
            let entity = cx.entity().downgrade();
            let osk_el = render_osk_deck(
                OskDeckProps {
                    osk,
                    query: self.desktop_apps.query.clone(),
                    placeholder: t("bigpicture.desktop_apps.search_placeholder"),
                    matches: Some(visible.len()),
                    is_filename: false,
                    recent_strip: None,
                    on_key: Rc::new(move |ri, ci, key, _w, cx| {
                        if let Err(e) = entity.update(cx, |this, cx| {
                            if let Some(st) = &mut this.desktop_apps.osk {
                                st.row = ri;
                                st.col = ci;
                            }
                            this.apply_desktop_apps_osk_key(key, cx);
                        }) {
                            tracing::debug!("desktop apps OSK target released: {e:#}");
                        }
                    }),
                },
                c,
                m,
                cx,
            );
            div()
                .absolute()
                .inset_0()
                .size_full()
                .child(centered)
                .child(osk_el)
                .into_any_element()
        } else {
            centered
        }
    }
}
