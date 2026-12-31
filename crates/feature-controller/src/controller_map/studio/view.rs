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
        Page::Test => format!(
            "{} · {}",
            t("settings.subtab.controller.test"),
            t("game.compat.title")
        )
        .into(),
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
    pub(super) fn field(&self, item: Item, kind: ControllerKind) -> (SharedString, SharedString) {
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
                self.device
                    .and_then(|index| self.devices.targets.get(index))
                    .map(|(id, name)| universal::device_name(&self.devices.targets, id, name))
                    .unwrap_or_else(|| {
                        if self.devices.targets.is_empty() {
                            t("settings.controller_map.universal.missing")
                        } else {
                            t("game.common.select")
                        }
                    }),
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
            Item::Link if self.discovering => t("settings.common.loading"),
            Item::Link
                if !cfg!(windows) && self.device.is_none() && !self.devices.targets.is_empty() =>
            {
                t("game.common.select")
            }
            Item::Link => {
                if self.linked(cx) || (!cfg!(windows) && self.devices.targets.is_empty()) {
                    t("settings.saves.ludusavi_check_again")
                } else {
                    t("settings.controller_map.universal.link")
                }
            }
            Item::Save if matches!(self.draft.base.id.as_str(), DESK | SWAP) => {
                t("settings.controller_map.studio.save_as")
            }
            Item::Save if self.custom() => t("settings.controller_map.studio.update"),
            Item::Save => t("settings.common.save"),
            Item::Copy => t("settings.controller_map.games.profile_duplicate"),
            Item::Assign
                if self.assigned(cx) && self.local.matching(&self.draft.layout).is_none() =>
            {
                t("settings.controller_map.universal.link")
            }
            Item::Assign if self.assigned(cx) => t("settings.controller_map.studio.already"),
            Item::Assign if self.dirty(cx) && self.custom() => {
                t("settings.controller_map.studio.apply_copy")
            }
            Item::Assign if self.dirty(cx) || self.draft.base.id.is_empty() => {
                t("settings.controller_map.studio.save_apply")
            }
            Item::Assign => t("settings.controller_map.studio.assign"),
            Item::Backup => t("settings.controller_map.studio.backup"),
            Item::Trial if self.trial.is_some() => t("settings.controller_map.cal.rumble_stop"),
            Item::Trial => t("settings.controller_map.studio.real"),
            Item::Close => t("settings.media.close"),
            _ => "".into(),
        }
    }

    fn hint(&self) -> SharedString {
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
        "".into()
    }

    fn footer(&self, kind: ControllerKind, cx: &Context<ButtonMapPanel>) -> Div {
        use irori_ui_dialogs::controller_ui::{render_button_badge, render_text_keycap};
        let c = UiColors::of(cx);
        let status = self.hint();
        let mut hints = wrap_row().flex_1().min_w_0().gap_x_4().gap_y_1().text_sm();
        let key = |badge: AnyElement, text: SharedString| row().gap_1p5().child(badge).child(text);
        let pad = |input, label| {
            self.pad
                .button_for(input, kind)
                .map(|b| key(render_button_badge(b, kind, cx), label))
        };
        if self.previewing {
            hints = hints.child(
                row()
                    .gap_1p5()
                    .child(render_button_badge(PadButton::Start, kind, cx))
                    .child("/")
                    .child(key(
                        render_text_keycap("Esc", cx),
                        t("settings.controller_map.job.back"),
                    )),
            );
        } else if status.is_empty() {
            let current = self.items().get(self.cursor).copied();
            let osk = self.keyboard.is_some();
            hints = hints.child(key(
                render_text_keycap(if osk { "↕ ↔" } else { "↑↓" }, cx),
                t("settings.controller_map.studio.move"),
            ));
            if !osk && current.is_some_and(Item::adjustable) {
                hints = hints.child(key(
                    render_text_keycap("←→", cx),
                    t("settings.controller_map.studio.adjust"),
                ));
            }
            if osk || current.is_some_and(|i| i != Item::Preview && !self.disabled(i, cx)) {
                hints = hints.children(pad(
                    GamepadInput::Confirm,
                    t("settings.controller_map.overview.confirm_short"),
                ));
            }
            if self.page != Page::Save && !osk {
                hints = hints.children(pad(GamepadInput::Menu, page_name(Page::Save)));
            }
            hints = hints.children(pad(
                GamepadInput::Back,
                t("settings.controller_map.job.back"),
            ));
        } else {
            hints = hints
                .text_color(if self.confirm.is_some() || self.trial.is_some() {
                    c.warn_fg
                } else {
                    c.fg
                })
                .child(status);
        }
        let close = if self.previewing {
            t("settings.controller_map.cal.rumble_stop")
        } else if self.confirm == Some(Item::Close) {
            t("settings.optiscaler.discard")
        } else if self.confirm.is_some()
            || self.listening
            || self.keyboard.is_some()
            || self.trial.is_some()
        {
            t("settings.common.cancel")
        } else {
            self.title(Item::Close, cx)
        };
        row_between()
            .gap_2()
            .pt_2()
            .border_t_1()
            .border_color(c.hairline)
            .child(hints)
            .when(self.confirm == Some(Item::Profile), |r| {
                r.child(
                    Button::new("studio-confirm-profile")
                        .small()
                        .primary()
                        .label(t("settings.controller_map.overview.confirm_short"))
                        .on_click(cx.listener(|panel, _, w, cx| {
                            if let Some(s) = &mut panel.studio
                                && s.confirm == Some(Item::Profile)
                            {
                                s.activate(0, w, cx);
                                cx.notify();
                            }
                        })),
                )
            })
            .child(control(Item::Close, close, cx).outline())
    }

    fn highlight_row(&self, item: Item, line: Div, cx: &App) -> Div {
        let c = UiColors::of(cx);
        let active = self.items().get(self.cursor) == Some(&item) && self.keyboard.is_none();
        line.rounded_lg()
            .border_1()
            .border_color(c.hairline.opacity(0.))
            .when(active, |r| {
                r.border_color(c.primary.opacity(0.85))
                    .bg(c.primary.opacity(0.105))
            })
    }

    fn command(&self, item: Item, kind: ControllerKind, cx: &Context<ButtonMapPanel>) -> Button {
        let hint = match item {
            Item::Listen => Some(GamepadInput::Search),
            Item::Undo => Some(GamepadInput::Alt),
            _ => None,
        };
        let title = self.title(item, cx);
        let title = if let Some(input) = hint {
            format!("{}  {}", self.shortcut(kind, input), title).into()
        } else {
            title
        };
        let on = self.items().get(self.cursor) == Some(&item)
            || self.confirm == Some(item)
            || (self.listening && item == Item::Listen);
        let button = control(item, title, cx).disabled(self.disabled(item, cx));
        if on {
            button.primary()
        } else {
            button.outline()
        }
    }

    fn row(&self, item: Item, kind: ControllerKind, cx: &Context<ButtonMapPanel>) -> Div {
        let c = UiColors::of(cx);
        let line = row_between().gap_1().flex_wrap().px_2().py_0p5();
        let line = if item.adjustable() || item == Item::Preview {
            self.highlight_row(item, line, cx)
        } else {
            line
        };
        if item.adjustable() {
            let (name, mut value) = self.field(item, kind);
            if item == Item::Profile
                && self.confirm == Some(item)
                && let Some(id) = &self.pending_profile
            {
                value = layout_choices(
                    &models(cx).settings.read(cx).app.controller.universal,
                    false,
                )
                .into_iter()
                .find(|(key, _)| key == id)
                .map(|(_, name)| name)
                .unwrap_or_else(|| t("settings.controller_map.games.profile_new"));
            }
            return line
                .child(div().text_sm().min_w_0().child(name))
                .child(self.selector(item, value, kind, cx));
        }
        let message = match item {
            Item::Preview => {
                if self.previewing {
                    return line.py_2().child(
                        div()
                            .text_sm()
                            .text_color(c.success_fg)
                            .child(t("settings.controller_map.studio.press")),
                    );
                }
                let badge = self
                    .pad
                    .button_for(GamepadInput::Confirm, kind)
                    .map(|b| irori_ui_dialogs::controller_ui::render_button_badge(b, kind, cx));
                return line.child(
                    control(item, t("settings.controller_map.studio.preview"), cx)
                        .w_full()
                        .ghost()
                        .disabled(self.busy)
                        .children(badge),
                );
            }
            Item::Assign if self.dirty(cx) || self.local.matching(&self.draft.layout).is_none() => {
                t("settings.controller_map.studio.local")
            }
            Item::Link if self.discovering => "".into(),
            Item::Link if !cfg!(windows) && self.devices.targets.is_empty() => {
                t("settings.controller_map.universal.discovery")
            }
            Item::Link if !self.linked(cx) => t("game.steam_link.not_linked"),
            Item::Link if !cfg!(target_os = "linux") => {
                t("settings.controller_map.universal.manual")
            }
            Item::Link if self.checked.as_ref() == Some(&self.draft.layout) => {
                t("settings.controller_map.universal.verified")
            }
            Item::Link => t("settings.controller_map.universal.linked"),
            Item::Trial if !self.linked(cx) => t("settings.controller_map.studio.local"),
            Item::Trial => t("settings.controller_map.studio.emergency"),
            _ => "".into(),
        };
        line.when(!message.is_empty(), |r| {
            r.child(txt_xs(message, c.muted).flex_1().min_w_0())
        })
        .justify_end()
        .child(self.command(item, kind, cx))
    }

    fn editor(&self, kind: ControllerKind, cx: &Context<ButtonMapPanel>) -> Div {
        let mut form = col().gap_1p5();
        let items = self.items();
        for &item in &items {
            match item {
                Item::Listen | Item::Undo => continue,
                Item::Key(0) if items.contains(&Item::Key(1)) => {
                    let mut line = wrap_row().w_full().gap_1().justify_between();
                    for entry in (0..4).map(Item::Key) {
                        let (dir, key) = self.field(entry, kind);
                        let field = row()
                            .px_1()
                            .py_0p5()
                            .gap_1()
                            .child(dir)
                            .child(self.selector(entry, key, kind, cx));
                        line = line.child(self.highlight_row(entry, field, cx));
                    }
                    form = form.child(line);
                }
                Item::Key(1..) => continue,
                _ => form = form.child(self.row(item, kind, cx)),
            }
        }
        form
    }

    fn save_form(&self, kind: ControllerKind, cx: &Context<ButtonMapPanel>) -> Div {
        let mut form = col().gap_2().child(self.text_entry(kind, cx));
        for item in self.items() {
            if item == Item::Copy {
                continue;
            }
            if item == Item::Save {
                let line = wrap_row()
                    .justify_end()
                    .gap_2()
                    .px_2()
                    .child(self.command(item, kind, cx))
                    .when(self.custom(), |r| {
                        r.child(self.command(Item::Copy, kind, cx))
                    });
                form = form.child(line);
            } else {
                form = form.child(self.row(item, kind, cx));
            }
        }
        form
    }

    fn save_summary(&self, kind: ControllerKind, cx: &App) -> Div {
        if let Some((local, imported)) = &self.sharing.conflict {
            return self.sharing.compare(local, imported, kind, cx);
        }
        let c = UiColors::of(cx);
        let layout = &self.draft.layout;
        let mut content = col().gap_3().child(
            div()
                .text_sm()
                .font_semibold()
                .truncate()
                .child(self.field(Item::Profile, kind).1),
        );
        if self.confirm == Some(Item::Backup) {
            return content.children(
                layout
                    .bindings
                    .iter()
                    .filter(|b| draft::native_swap(layout, b).is_some())
                    .map(|b| bindings::binding(b, kind, cx)),
            );
        }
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
                if self.confirm == Some(Item::Save) {
                    c.warn_fg
                } else {
                    c.muted
                },
            ))
        }
        content.child(bindings::preview(layout, kind, cx))
    }

    fn review(&self, kind: ControllerKind, live: &LivePadSnapshot, cx: &App) -> Div {
        let colors = UiColors::of(cx);
        let layout = &self.draft.layout;
        let badge = |support| {
            let (title, color) = match support {
                Support::Direct => (
                    t("settings.controller_map.studio.direct"),
                    colors.success_fg,
                ),
                Support::Link => (t("settings.controller_map.studio.local"), colors.muted),
                Support::Unknown => (t("settings.controller_map.studio.unknown"), colors.muted),
                Support::Unsupported => (
                    t("settings.controller_map.cal.rumble_unsupported_tag"),
                    colors.warn_fg,
                ),
            };
            div().text_sm().text_color(color).child(title)
        };
        let rows = layout
            .bindings
            .iter()
            .map(|b| {
                (
                    b,
                    compatibility(
                        layout,
                        b,
                        self.destination,
                        self.caps(),
                        &self.devices.outputs,
                    ),
                )
            })
            .collect::<Vec<_>>();
        let common = rows
            .first()
            .map(|(_, s)| *s)
            .filter(|v| rows.iter().all(|(_, s)| s == v));
        let mut list = col().gap_1().children(common.map(badge));
        for (b, status) in rows {
            let hits = draft::active(b, live);
            let line = row_between()
                .flex_wrap()
                .gap_1()
                .rounded_lg()
                .py_1()
                .when(hits.is_empty(), |r| r.child(bindings::binding(b, kind, cx)))
                .when(!hits.is_empty(), |r| {
                    r.bg(colors.success.opacity(0.16))
                        .children(hits.iter().map(|h| bindings::binding(h, kind, cx)))
                })
                .when(common.is_none(), |r| r.child(badge(status)));
            list = list.child(line);
        }
        list.when(self.destination >= 2, |r| {
            r.child(txt_xs(
                t("settings.controller_map.universal.needs"),
                colors.muted,
            ))
        })
    }

    fn tabs(&self, kind: ControllerKind, cx: &Context<ButtonMapPanel>) -> Div {
        let c = UiColors::of(cx);
        let shoulder =
            |key| irori_ui_dialogs::controller_ui::render_text_keycap(self.shortcut(kind, key), cx);
        let mut tabs = wrap_row()
            .gap_1()
            .rounded_lg()
            .p_1()
            .bg(c.muted_bg.opacity(0.53))
            .when(!self.previewing && self.trial.is_none(), |r| {
                r.child(shoulder(GamepadInput::PrevPage))
            });
        for page in PAGES {
            let button = Button::new(ElementId::Name(format!("studio-tab-{page:?}").into()))
                .debug_selector(move || format!("studio-tab-{page:?}"))
                .flex_grow(1.)
                .min_h(rems(2.))
                .rounded(CAPSULE_RADIUS)
                .label(page_name(page))
                .tooltip(t("settings.controller_map.studio.tabs"))
                .disabled(self.busy || self.trial.is_some())
                .on_click(cx.listener(move |p, _, _, cx| {
                    if let Some(s) = &mut p.studio {
                        s.go(page);
                    }
                    cx.notify();
                }));
            tabs = tabs.child(if page == self.page {
                button.primary()
            } else {
                button.ghost()
            });
        }
        tabs.when(!self.previewing && self.trial.is_none(), |r| {
            r.child(shoulder(GamepadInput::NextPage))
        })
    }
    pub(super) fn shortcut(&self, kind: ControllerKind, input: GamepadInput) -> &'static str {
        self.pad
            .button_for(input, kind)
            .map_or("", |b| kind.button_label(b))
    }
}

impl ButtonMapPanel {
    pub(in crate::controller_map) fn render_studio(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(s) = &self.studio else {
            return div().into_any_element();
        };
        let kind = s.pad.display_kind(Self::actual_kind(cx));
        let page = s.page;
        let test = (page == Page::Test && s.keyboard.is_none()).then(|| {
            let live = gamepad::model(cx)
                .map(|m| m.read(cx).telemetry().clone())
                .unwrap_or_default();
            let diagram = self.studio_test_diagram(kind, &live, w, cx);
            (diagram, live)
        });
        let diagram = (page == Page::Edit).then(|| self.render_portable_stage(None, kind, w, cx));
        let Some(s) = &self.studio else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let cap = (irori_ui::style::visible_size(w).height - w.rem_size() * 13.)
            .max(w.rem_size() * 7.)
            .min(w.rem_size() * 32.);
        let wide = irori_ui::components::clamped_modal_width(61., w) >= w.rem_size() * 37.;
        let mut form = col().gap_2();
        let side = if let Some(osk) = s.keyboard {
            form = form.child(s.text_entry(kind, cx)).child(
                Studio::keys(osk, cx)
                    .id("studio-keys")
                    .max_h((cap - w.rem_size() * 2.5).max(w.rem_size() * 3.))
                    .overflow_y_scroll()
                    .track_scroll(&s.key_scroll),
            );
            None
        } else if let Some(diagram) = diagram {
            form = s.editor(kind, cx);
            Some(
                col().items_center().gap_2().child(diagram).child(
                    wrap_row()
                        .justify_center()
                        .gap_2()
                        .child(s.command(Item::Listen, kind, cx))
                        .child(s.command(Item::Undo, kind, cx)),
                ),
            )
        } else if let Some((diagram, live)) = test {
            if s.has_text_field() {
                form = form.child(s.text_entry(kind, cx))
            }
            form = form.children(s.items().into_iter().map(|i| s.row(i, kind, cx)));
            Some(
                col()
                    .gap_2()
                    .child(diagram)
                    .child(s.review(kind, &live, cx)),
            )
        } else {
            form = s.save_form(kind, cx);
            Some(s.save_summary(kind, cx))
        };
        let viewport = |d: Div| {
            d.id("studio-viewport")
                .max_h(cap)
                .overflow_y_scroll()
                .track_scroll(&s.scroll)
        };
        let body = match side {
            Some(side) if wide => {
                let edit = s.page == Page::Edit;
                let side = side
                    .w(gpui_kit::relative(if edit { 0.39 } else { 0.43 }))
                    .flex_shrink_0()
                    .when(!edit, |r| r.p_3().rounded_lg().bg(c.muted_bg.opacity(0.6)))
                    .id("studio-details")
                    .track_scroll(&s.details)
                    .max_h(cap)
                    .overflow_y_scroll();
                let fields = viewport(form.flex_1());
                let line = row_between().gap_3();
                if edit {
                    line.child(side).child(fields)
                } else {
                    line.child(fields).child(side)
                }
                .into_any_element()
            }
            Some(side) => viewport(form.child(side)).into_any_element(),
            None => viewport(form).into_any_element(),
        };
        let name = if s.dirty(cx) {
            t("settings.optiscaler.status.unsaved")
        } else if s.origin.is_some() && s.game_index().is_some() {
            s.field(Item::Game, kind).1
        } else {
            format!("{} · r{}", s.draft.layout.name, s.draft.layout.revision).into()
        };
        col()
            .gap_3()
            .debug_selector(|| "controller-studio".into())
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::studio_key))
            .child(
                row_between()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .child(t("settings.controller_map.studio.title")),
                    )
                    .child(div().min_w_0().truncate().child(neutral_pill_tag(name, cx))),
            )
            .child(s.tabs(kind, cx))
            .child(body)
            .child(s.footer(kind, cx))
            .into_any_element()
    }
}
