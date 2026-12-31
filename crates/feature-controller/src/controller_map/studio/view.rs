use super::*;
use gpui_kit::StatefulInteractiveElement as _;
use irori_ui::settings_widgets::neutral_pill_tag;

pub(super) fn label(input: &str, kind: ControllerKind) -> SharedString {
    match input {
        "stick.left" => t("settings.controller_map.cal.sticks_left"),
        "stick.right" => t("settings.controller_map.cal.sticks_right"),
        "mouse.left" => t("settings.controller_map.steam_controller.paddle_mouse_left"),
        "mouse.right" => t("settings.controller_map.steam_controller.paddle_mouse_right"),
        "mouse.move" => t("settings.controller_map.steam_controller.gyro_mouse"),
        "keys.4way" => t("settings.controller_map.studio.four"),
        "key" => t("settings.controller_map.overview.col_keyboard"),
        "Space" => t("settings.controller_map.universal.space"),
        "" => t("settings.controller_map.wizard.default_skipped"),
        other => physical(other)
            .map(|b| wizard::calibration_button_name(b, kind))
            .unwrap_or_else(|| {
                button(other)
                    .unwrap_or_else(|| bindings::physical_key(other))
                    .to_owned()
                    .into()
            }),
    }
}

fn page_name(page: Page) -> SharedString {
    match page {
        Page::Edit => t("settings.common.edit"),
        Page::Check => t("game.compat.title"),
        Page::Test => t("settings.subtab.controller.test"),
        Page::Save => t("settings.common.save"),
    }
}

pub(super) fn platform(index: usize) -> SharedString {
    match index {
        0 => "Irori · SDL",
        1 => "Linux · InputPlumber",
        2 => "Windows · PadForge",
        _ => "macOS · OpenJoystickDriver (beta)",
    }
    .into()
}
fn action(item: Item) -> Button {
    let id = format!("studio-{item:?}");
    Button::new(ElementId::Name(id.clone().into()))
        .debug_selector(move || id.clone())
        .outline()
        .small()
        .min_h(rems(2.))
        .rounded(CAPSULE_RADIUS)
}

fn control(item: Item, text: SharedString, cx: &Context<ButtonMapPanel>) -> Button {
    action(item)
        .label(text)
        .on_click(cx.listener(move |panel, _, w, cx| {
            if let Some(studio) = &mut panel.studio {
                studio.apply(item, 1, w, cx);
            }
            cx.notify();
        }))
}

impl Studio {
    fn field(&self, item: Item, kind: ControllerKind) -> (SharedString, SharedString) {
        let chosen = self.draft.selected();
        match item {
            Item::Profile => (
                t("settings.controller_map.games.profile_label"),
                match self.draft.base.id.as_str() {
                    "" => t("settings.controller_map.games.profile_new"),
                    DESK => t("settings.controller_map.universal.keyboard"),
                    SWAP => t("settings.controller_map.universal.swap"),
                    _ => self.draft.base.name.clone().into(),
                },
            ),
            Item::Source => (
                t("settings.controller_map.studio.input"),
                label(&self.draft.input, kind),
            ),
            Item::Action => (
                t("settings.controller_map.overview.col_action"),
                label(chosen.map_or("", |b| &b.action), kind),
            ),
            Item::Key(i) => {
                let keys = chosen.and_then(|b| b.keys.as_ref());
                let key = keys
                    .and_then(|ks| ks.get(i).map(String::as_str))
                    .or_else(|| chosen.and_then(|b| b.key.as_deref()))
                    .unwrap_or_default();
                let title = if keys.is_some() {
                    ["↑", "←", "↓", "→"]
                        .get(i)
                        .copied()
                        .unwrap_or_default()
                        .into()
                } else {
                    t("settings.controller_map.overview.col_keyboard")
                };
                (title, label(key, kind))
            }
            Item::Adjustment => {
                if let Some(b) = chosen {
                    if b.action == "mouse.move" {
                        (
                            t("settings.pref.speed"),
                            format!("{} px/s", b.speed_px_s.unwrap_or(800)).into(),
                        )
                    } else {
                        (
                            if b.keys.is_some() {
                                t("settings.controller_map.studio.deadzone")
                            } else {
                                t("settings.controller_map.studio.threshold")
                            },
                            format!("{:.1}%", draft::ratio(b) * 100.)
                                .replace(".0%", "%")
                                .into(),
                        )
                    }
                } else {
                    ("".into(), "".into())
                }
            }
            Item::Platform => (t("game.common.platform"), platform(self.destination)),
            Item::Share => (
                t("settings.controller_map.studio.share"),
                self.sharing.transfer_label(),
            ),
            Item::Device => (
                t("settings.controller_map.studio.device"),
                self.devices
                    .targets
                    .get(self.device)
                    .map(|(_, name)| name.clone().into())
                    .unwrap_or_else(|| t("settings.controller_map.universal.missing")),
            ),
            Item::Game => (
                t("settings.gamescope.stage_game"),
                self.game_index()
                    .and_then(|i| {
                        self.library
                            .as_ref()
                            .and_then(|lib| lib.games.get(i).map(|(_, name)| name.clone().into()))
                    })
                    .unwrap_or_else(|| t("game.common.select")),
            ),
            _ => ("".into(), "".into()),
        }
    }
    fn title(&self, item: Item, cx: &App) -> SharedString {
        match item {
            Item::Listen => t("settings.controller_map.studio.listen"),
            Item::Undo => t("settings.mods_quick.undo"),
            Item::Link => {
                if self.linked(cx) {
                    t("settings.saves.ludusavi_check_again")
                } else {
                    t("settings.controller_map.universal.link")
                }
            }
            Item::Save if matches!(self.draft.base.id.as_str(), DESK | SWAP) => {
                t("settings.controller_map.studio.save_as")
            }
            Item::Save => t("settings.common.save"),
            Item::Copy => t("settings.controller_map.games.profile_duplicate"),
            Item::Assign => t("settings.controller_map.studio.assign"),
            Item::Backup => t("settings.controller_map.studio.backup"),
            Item::Trial if self.trial.is_some() => t("settings.controller_map.cal.rumble_stop"),
            Item::Trial => t("settings.controller_map.studio.real"),
            Item::Close => t("settings.media.close"),
            _ => "".into(),
        }
    }

    fn review(&self, kind: ControllerKind, cx: &App) -> Div {
        let colors = UiColors::of(cx);
        let mut list = col().gap_2();
        for b in &self.draft.layout.bindings {
            let support = compatibility(
                &self.draft.layout,
                b,
                self.destination,
                self.caps(),
                &self.devices.outputs,
            );
            let title = match support {
                Support::Direct => t("settings.controller_map.studio.direct"),
                Support::Link => t("settings.controller_map.studio.local"),
                Support::Unknown => t("settings.controller_map.studio.unknown"),
                Support::Unsupported => t("settings.controller_map.cal.rumble_unsupported_tag"),
            };
            let color = match support {
                Support::Direct => colors.success_fg,
                Support::Unsupported => colors.warn_fg,
                _ => colors.muted,
            };
            list = list.child(
                row_between()
                    .flex_wrap()
                    .gap_1()
                    .child(bindings::binding(b, kind, cx))
                    .child(txt_xs(title, color)),
            );
        }
        list
    }

    fn hint(&self, kind: ControllerKind, cx: &App) -> SharedString {
        if self.trial.is_some() {
            return t("settings.controller_map.studio.emergency");
        }
        if self.busy {
            return t("settings.common.loading");
        }
        if self.listening {
            return t("settings.controller_map.studio.press");
        }
        if let Some(pending) = self.confirm {
            return match pending {
                Item::Close | Item::Profile => t("settings.controller_map.studio.discard"),
                Item::Save => t("settings.controller_map.studio.revision"),
                Item::Backup => t("settings.controller_map.studio.only_buttons"),
                Item::Assign => t("settings.controller_map.studio.automatic"),
                Item::Link if !cfg!(target_os = "linux") => {
                    t("settings.controller_map.universal.needs")
                }
                Item::Trial => t("settings.controller_map.studio.emergency"),
                _ => t("settings.controller_map.overview.confirm_short"),
            };
        }
        if let Some(message) = &self.notice {
            return message.clone();
        }
        let pad = ButtonMap::from_prefs(&ButtonMapPanel::prefs(cx));
        let get = |input| {
            pad.button_for(input, kind)
                .map_or("", |b| kind.button_label(b))
        };
        format!(
            "↑ ↓    ·    ← →      {} / {}  {}      {}  {}      {}  {}",
            get(GamepadInput::PrevPage),
            get(GamepadInput::NextPage),
            t("settings.controller_map.studio.tabs"),
            get(GamepadInput::Confirm),
            t("settings.controller_map.overview.confirm_short"),
            get(GamepadInput::Back),
            t("settings.controller_map.job.back")
        )
        .into()
    }

    fn row(&self, item: Item, kind: ControllerKind, cx: &mut Context<ButtonMapPanel>) -> Div {
        let colors = UiColors::of(cx);
        let active = self.items().get(self.cursor) == Some(&item);
        let mut line = row_between()
            .gap_2()
            .rounded_lg()
            .px_2()
            .py_0p5()
            .when(active, |d| d.bg(colors.primary.opacity(0.105)));
        if item.adjustable() {
            let (name, value) = self.field(item, kind);
            return line
                .flex_wrap()
                .child(div().text_sm().min_w_0().child(name))
                .child(self.selector(item, value, kind, cx));
        }
        if item == Item::Preview && self.trial.is_some() {
            return div();
        }
        if item == Item::Preview {
            return line.py_2().child(txt_xs(
                t("settings.controller_map.studio.preview"),
                colors.fg,
            ));
        }
        let mut button = control(item, self.title(item, cx), cx).disabled(self.disabled(item, cx));
        if item == Item::Save || self.confirm == Some(item) {
            button = button.primary();
        }
        if item == Item::Link {
            let status = if self.linked(cx)
                && self.checked.as_ref() == Some(&self.draft.layout)
                && cfg!(target_os = "linux")
            {
                t("settings.controller_map.universal.verified")
            } else if self.linked(cx) {
                if cfg!(target_os = "linux") {
                    t("settings.controller_map.universal.linked")
                } else {
                    t("settings.controller_map.universal.manual")
                }
            } else {
                t("game.steam_link.not_linked")
            };
            line = line.child(txt_xs(status, colors.muted));
        } else if item == Item::Trial {
            line = line.child(txt_xs(
                if self.linked(cx) {
                    t("settings.controller_map.studio.emergency")
                } else {
                    t("settings.controller_map.studio.local")
                },
                colors.muted,
            ));
        }
        line.flex_wrap().child(button)
    }

    fn extra(&self, kind: ControllerKind, live: &LivePadSnapshot, cx: &App) -> Div {
        let c = UiColors::of(cx);
        let mut content = col().gap_2();
        match self.page {
            Page::Edit => {
                if let Some(b) = self.draft.selected() {
                    content =
                        content.child(row().justify_center().child(bindings::binding(b, kind, cx)));
                }
            }
            Page::Check => {
                content = content.child(self.review(kind, cx));
                if self.destination >= 2 {
                    content = content.child(txt_xs(
                        t("settings.controller_map.universal.needs"),
                        c.muted,
                    ));
                }
            }
            Page::Test => {
                let hits = &self.draft.layout;
                let live_actions = hits
                    .bindings
                    .iter()
                    .flat_map(|b| draft::active(b, live))
                    .collect::<Vec<_>>();
                if live_actions.is_empty() {
                    content = content.child(bindings::preview(hits, kind, cx));
                } else {
                    content = content.child(
                        wrap_row()
                            .gap_3()
                            .p_2()
                            .rounded_lg()
                            .bg(c.primary.opacity(0.12))
                            .children(live_actions.iter().map(|b| bindings::binding(b, kind, cx))),
                    );
                }
            }
            Page::Save => {
                if let Some((local, imported)) = &self.sharing.conflict {
                    return self.sharing.compare(local, imported, kind, cx);
                }
                let layout = &self.draft.layout;
                content = content.child(bindings::preview(layout, kind, cx));
                if self.custom()
                    && let Some(data) = &self.library
                    && let Some(indices) = data.used.get(&layout.id)
                    && !indices.is_empty()
                {
                    let names = indices
                        .iter()
                        .filter_map(|&i| data.games.get(i).map(|(_, name)| name.as_str()))
                        .collect::<Vec<_>>();
                    content = content.child(txt_xs(
                        t_args(
                            "settings.controller_map.studio.affected",
                            &[("games", &names.join(", "))],
                        ),
                        c.warn_fg,
                    ))
                }
                if self.confirm == Some(Item::Backup) {
                    content = content.children(
                        layout
                            .bindings
                            .iter()
                            .filter(|b| draft::native_swap(&self.draft.layout, b).is_some())
                            .map(|b| bindings::binding(b, kind, cx)),
                    );
                }
            }
        }
        content
    }
}

impl ButtonMapPanel {
    pub(in crate::controller_map) fn render_studio(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = ButtonMap::from_prefs(&Self::prefs(cx)).display_kind(Self::actual_kind(cx));
        let diagram = self
            .studio
            .as_ref()
            .is_some_and(|s| s.page == Page::Edit)
            .then(|| self.render_portable_stage(None, kind, w, cx));
        let Some(s) = &self.studio else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let live = gamepad::model(cx)
            .map(|m| m.read(cx).telemetry().clone())
            .unwrap_or_default();
        let mut tabs = wrap_row().gap_1();
        for page in PAGES {
            let name = page_name(page);
            let button = Button::new(ElementId::Name(format!("studio-tab-{page:?}").into()))
                .debug_selector(move || format!("studio-tab-{page:?}"))
                .small()
                .min_h(rems(2.))
                .rounded(CAPSULE_RADIUS)
                .label(name)
                .on_click(cx.listener(move |p, _, _, cx| {
                    if let Some(s) = &mut p.studio {
                        s.go(page);
                    }
                    cx.notify();
                }));
            tabs = tabs.child(if page == s.page {
                button.outline()
            } else {
                button.ghost()
            });
        }
        let mut content = col().gap_2().children(diagram);
        if s.has_text_field() {
            content = content.child(s.text_entry(kind, cx));
        }
        let items = if let Some(osk) = s.keyboard {
            content = content.child(Studio::keys(osk, cx));
            Vec::new()
        } else {
            s.items()
        };
        let focused = items.get(s.cursor).copied();
        for &item in &items {
            let joint = match item {
                Item::Key(0) if items.contains(&Item::Key(1)) => {
                    Some(vec![item, Item::Key(1), Item::Key(2), Item::Key(3)])
                }
                Item::Key(1..) | Item::Undo | Item::Copy => continue,
                Item::Save if s.custom() => Some(vec![Item::Copy, Item::Save]),
                Item::Listen => Some(vec![Item::Listen, Item::Undo]),
                _ => None,
            };
            if let Some(group) = joint {
                let mut line = wrap_row().w_full().gap_2().justify_end().px_2();
                if item == Item::Listen {
                    line = line
                        .child(txt_xs(t("settings.controller_map.studio.press"), c.muted).flex_1());
                }
                for entry in group {
                    let active = Some(entry) == focused;
                    if matches!(entry, Item::Key(_)) {
                        let (direction, key) = s.field(entry, kind);
                        line = line.child(
                            row()
                                .gap_1()
                                .px_1()
                                .rounded_lg()
                                .flex_1()
                                .when(active, |r| r.bg(c.primary.opacity(0.14)))
                                .child(div().text_sm().child(direction))
                                .child(s.selector(entry, key, kind, cx)),
                        );
                    } else {
                        let button =
                            control(entry, s.title(entry, cx), cx).disabled(s.disabled(entry, cx));
                        line = line.child(if active { button.primary() } else { button });
                    }
                }
                content = content.child(line);
            } else {
                content = content.child(s.row(item, kind, cx));
            }
        }
        if s.keyboard.is_none() {
            content = content.child(s.extra(kind, &live, cx));
        }
        let title = t("settings.controller_map.studio.title");
        let name = if s.dirty(cx) {
            t("settings.optiscaler.status.unsaved")
        } else {
            format!("{} · r{}", s.draft.layout.name, s.draft.layout.revision).into()
        };
        let cap = (irori_ui::style::visible_size(w).height - w.rem_size() * 13.)
            .max(w.rem_size() * 7.)
            .min(w.rem_size() * 32.);
        let body = content
            .id("studio-viewport")
            .max_h(cap)
            .overflow_y_scroll()
            .track_scroll(&s.scroll);
        let close = control(
            Item::Close,
            if s.confirm == Some(Item::Close) {
                t("settings.optiscaler.discard")
            } else {
                s.title(Item::Close, cx)
            },
            cx,
        );
        col()
            .gap_3()
            .debug_selector(|| "controller-studio".into())
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::studio_key))
            .child(
                row_between()
                    .gap_2()
                    .child(div().text_lg().font_semibold().child(title))
                    .child(div().min_w_0().truncate().child(neutral_pill_tag(name, cx))),
            )
            .child(tabs)
            .child(body)
            .child(
                row_between()
                    .gap_3()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        txt_xs(
                            s.hint(kind, cx),
                            if s.confirm.is_some() || s.trial.is_some() {
                                c.warn_fg
                            } else {
                                c.muted
                            },
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(close),
            )
            .into_any_element()
    }
}
