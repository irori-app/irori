//! Rendering for [`RetroView`]: Account connection card, emulator token sync
//! card, and a discrete link to `General -> Integrations` for notifications.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_engines::cheevos::Outcome;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::{RetroView, retroachievements_api_url};
use crate::common::{PILL, card, info_tip, plain_tooltip};
use crate::emulators::open::{self, open_engine};
use crate::emulators::ops::{engine_key, start_install};
use crate::emulators::ui::{
    discrete_link, install_engine_target, muted_xs, neutral_pill, row_between, semantic_pill,
};

fn inset_box(cx: &App) -> Div {
    let t = cx.theme();
    div()
        .rounded(t.radius)
        .bg(t.background)
        .border_1()
        .border_color(hairline_color(cx))
}

fn capsule_field(
    state: &Entity<InputState>,
    masked: bool,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = state.focus_handle(cx).is_focused(window);
    let theme = cx.theme();
    let border = if focused {
        theme.primary.opacity(0.65)
    } else {
        hairline_color(cx)
    };
    let mut input = Input::new(state)
        .appearance(false)
        .small()
        .disabled(disabled);
    if masked {
        input = input.mask_toggle();
    }
    h_flex()
        .w_full()
        .h(rems(1.95))
        .px_3()
        .items_center()
        .rounded_full()
        .bg(theme.background)
        .border_1()
        .border_color(border)
        .child(div().flex_1().min_w_0().child(input))
        .into_any_element()
}

fn tip_wrap(id: String, tip: SharedString, child: impl IntoElement) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
        .child(child)
        .into_any_element()
}

fn step_header(
    num: &'static str,
    title: SharedString,
    active: bool,
    done: bool,
    tip: Option<(&'static str, SharedString)>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> Div {
    let t = cx.theme();
    let badge = if done {
        semantic_pill(num, t.success, cx)
    } else if active {
        semantic_pill(num, t.primary, cx)
    } else {
        neutral_pill(num, cx)
    };
    row_between()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(badge)
                .child(div().text_sm().font_bold().child(title))
                .when_some(tip, |row, (key, text)| row.child(info_tip(key, text, cx))),
        )
        .children(trailing)
}

impl RetroView {
    fn render_account(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (fg, secondary) = (theme.foreground, theme.secondary);
        let hairline_col = hairline_color(cx);

        if let Some(name) = &self.account {
            let initials: String = name.chars().take(2).collect::<String>().to_uppercase();
            return inset_box(cx)
                .p_3()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            div()
                                .size(rems(2.1))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .font_bold()
                                .flex_shrink_0()
                                .bg(secondary)
                                .text_color(fg)
                                .border_1()
                                .border_color(hairline_col)
                                .child(initials),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .truncate()
                                        .child(name.clone()),
                                )
                                .child(muted_xs(t("manage.retro.syncing_progress"), cx).truncate()),
                        )
                        .child(
                            Button::new("retro-sign-out")
                                .xsmall()
                                .outline()
                                .rounded(PILL)
                                .icon(IconName::LogOut)
                                .label(t("manage.retro.sign_out"))
                                .loading(self.signing_out)
                                .disabled(self.signing_out)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.sign_out(window, cx)),
                                ),
                        ),
                )
                .into_any_element();
        }

        let api_url = retroachievements_api_url();
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_2()
                    .child(capsule_field(
                        &self.username,
                        false,
                        self.signing_in,
                        window,
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(div().flex_1().min_w_0().child(capsule_field(
                                &self.api_key,
                                true,
                                self.signing_in,
                                window,
                                cx,
                            )))
                            .child(info_tip("retro-key-tip", t("manage.retro.key_hint"), cx)),
                    ),
            )
            .children(
                self.error
                    .clone()
                    .map(|e| Alert::error("retro-error", e).into_any_element()),
            )
            .child(
                row_between()
                    .child(discrete_link(
                        "retro-open-settings",
                        t("manage.retro.key_link"),
                        Some(IconName::ExternalLink),
                        move |_, _, cx| cx.open_url(&api_url),
                        cx,
                    ))
                    .child(
                        Button::new("retro-sign-in")
                            .primary()
                            .xsmall()
                            .rounded(PILL)
                            .icon(IconName::LogIn)
                            .label(t("manage.retro.sign_in"))
                            .loading(self.signing_in)
                            .disabled(self.signing_in)
                            .on_click(cx.listener(|this, _, window, cx| this.sign_in(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_emulators(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted, success, info, danger) = (
            theme.foreground,
            theme.muted_foreground,
            theme.success,
            theme.info,
            theme.danger,
        );
        let hairline_col = hairline_color(cx);
        let connected = self.account.is_some();
        let openable = open::openable(cx);
        let running = &self.ops.read(cx).running;
        let opening_set = &openable.read(cx).opening;
        let installed_count = self.engines.iter().filter(|e| e.installed).count();

        let rows: Vec<AnyElement> =
            self.engines
                .iter()
                .enumerate()
                .map(|(ix, eng)| {
                    let sel = format!("retro-engine-{}", eng.id);
                    let status_el: AnyElement = if running.contains_key(&engine_key(&eng.id)) {
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(Spinner::new().xsmall())
                            .child(muted_xs(t("manage.emulators.progress.starting"), cx))
                            .into_any_element()
                    } else if let Some(res) = self.results.get(&eng.id) {
                        match &res.result {
                            Ok(Outcome::SignedIn(path)) => tip_wrap(
                                format!("ra-ok-{}", eng.id),
                                t_args(
                                    "manage.retro.emulator_signed_in",
                                    &[("engine", &res.name), ("path", &path.display().to_string())],
                                ),
                                semantic_pill(t("manage.retro.status.signed_in"), success, cx),
                            ),
                            Ok(Outcome::Enabled(_)) => {
                                let (id, name) =
                                    (eng.id.clone(), SharedString::from(eng.name.clone()));
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(tip_wrap(
                                        format!("ra-en-{}", eng.id),
                                        t_args(
                                            "manage.retro.emulator_enabled",
                                            &[("engine", &res.name)],
                                        ),
                                        semantic_pill(t("manage.retro.status.enabled"), info, cx),
                                    ))
                                    .when(eng.can_open, |row| {
                                        row.child(
                                            Button::new(ElementId::Name(
                                                format!("ra-open-{}", eng.id).into(),
                                            ))
                                            .outline()
                                            .xsmall()
                                            .rounded(PILL)
                                            .icon(IconName::Play)
                                            .label(t("manage.emulators.open.button"))
                                            .loading(opening_set.contains(&eng.id))
                                            .on_click(move |_, w, cx| {
                                                open_engine(id.clone(), name.clone(), w, cx)
                                            }),
                                        )
                                    })
                                    .into_any_element()
                            }
                            Err(e) => tip_wrap(
                                format!("ra-err-{}", eng.id),
                                t_args(
                                    "manage.retro.emulator_failed",
                                    &[("engine", &res.name), ("error", e)],
                                ),
                                semantic_pill(t("manage.retro.status.failed"), danger, cx),
                            ),
                        }
                    } else if eng.installed && eng.manual_login {
                        tip_wrap(
                            format!("ra-man-{}", eng.id),
                            t_args("manage.retro.emulator_enabled", &[("engine", &eng.name)]),
                            neutral_pill(t("manage.retro.manual_login"), cx),
                        )
                    } else if eng.installed {
                        neutral_pill(t("manage.retro.ready_to_sync"), cx).into_any_element()
                    } else if eng.downloadable {
                        let id = eng.id.clone();
                        Button::new(ElementId::Name(format!("ra-install-{}", eng.id).into()))
                            .ghost()
                            .xsmall()
                            .rounded(PILL)
                            .icon(IconName::Download)
                            .label(t("manage.emulators.install"))
                            .on_click(move |_, _, cx| {
                                start_install(install_engine_target(id.clone()), cx)
                            })
                            .into_any_element()
                    } else {
                        muted_xs(t("manage.retro.not_installed"), cx).into_any_element()
                    };

                    h_flex()
                        .id(ElementId::Name(sel.clone().into()))
                        .debug_selector(move || sel.clone())
                        .px_3()
                        .py_2()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .when(ix > 0, |r| r.border_t_1().border_color(hairline_col))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .size(rems(0.45))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(if eng.installed { success } else { hairline_col }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(if eng.installed { fg } else { muted })
                                        .truncate()
                                        .child(eng.name.clone()),
                                )
                                .child(muted_xs(eng.systems_hint.clone(), cx).truncate()),
                        )
                        .child(div().flex_shrink_0().child(status_el))
                        .into_any_element()
                })
                .collect();

        let busy = self.signing_emulators;
        let sync_label = match installed_count {
            0 => t("manage.retro.sign_in_emulators"),
            1 => t("manage.retro.sign_in_count_one"),
            n => t_args(
                "manage.retro.sign_in_count_other",
                &[("count", &n.to_string())],
            ),
        };
        let col = v_flex().gap_2p5().child(
            inset_box(cx)
                .w_full()
                .overflow_hidden()
                .child(v_flex().children(rows)),
        );
        if !connected {
            return col
                .child(
                    inset_box(cx)
                        .px_3()
                        .py_2()
                        .child(muted_xs(t("manage.retro.connect_first"), cx)),
                )
                .into_any_element();
        }
        col.child(
            inset_box(cx).overflow_hidden().child(
                v_flex()
                    .child(
                        h_flex()
                            .px_3()
                            .py_2()
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("manage.retro.hardcore")),
                                    )
                                    .child(muted_xs(t("manage.retro.hardcore_help"), cx)),
                            )
                            .child(
                                Switch::new("retro-hardcore")
                                    .checked(self.hardcore)
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        this.hardcore = *on;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .px_3()
                            .py_2()
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .border_t_1()
                            .border_color(hairline_col)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("manage.retro.suppress_osd")),
                                    )
                                    .child(muted_xs(t("manage.retro.suppress_osd_help"), cx)),
                            )
                            .child(
                                Switch::new("retro-suppress-osd")
                                    .checked(self.suppress_osd)
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        this.set_suppress_osd(*on, cx);
                                    })),
                            ),
                    ),
            ),
        )
        .child(capsule_field(&self.password, true, busy, window, cx))
        .children(
            self.emulator_error
                .clone()
                .map(|e| Alert::error("retro-emulator-error", e).into_any_element()),
        )
        .child(
            h_flex().justify_end().child(
                Button::new("retro-sign-in-emulators")
                    .primary()
                    .xsmall()
                    .rounded(PILL)
                    .icon(IconName::Gamepad2)
                    .label(sync_label)
                    .loading(busy)
                    .disabled(busy || installed_count == 0)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.sign_in_emulators(window, cx)),
                    ),
            ),
        )
        .into_any_element()
    }
}

impl Render for RetroView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            let user_ph = t("manage.retro.username");
            let key_ph = t("manage.retro.api_key");
            let pass_ph = t("manage.retro.password");
            self.username
                .update(cx, |s, cx| s.set_placeholder(user_ph, window, cx));
            self.api_key
                .update(cx, |s, cx| s.set_placeholder(key_ph, window, cx));
            self.password
                .update(cx, |s, cx| s.set_placeholder(pass_ph, window, cx));
        }
        let connected = self.account.is_some();
        let success = cx.theme().success;
        let account_card = card(cx)
            .flex_1()
            .min_w(rems(20.))
            .gap_3()
            .child(step_header(
                if connected { "✓" } else { "1" },
                t("manage.retro.account_title"),
                !connected,
                connected,
                None,
                connected.then(|| {
                    semantic_pill(t("manage.retro.connected"), success, cx).into_any_element()
                }),
                cx,
            ))
            .child(self.render_account(window, cx));

        let auto_sync_engines: Vec<&str> = self
            .engines
            .iter()
            .filter(|e| e.installed && !e.manual_login)
            .map(|e| e.id.as_str())
            .collect();
        let emulators_synced = connected
            && !auto_sync_engines.is_empty()
            && auto_sync_engines.iter().all(|id| {
                self.results
                    .get(*id)
                    .is_some_and(|r| matches!(r.result, Ok(Outcome::SignedIn(_))))
            });
        let emulators_card = card(cx)
            .flex_1()
            .min_w(rems(20.))
            .gap_3()
            .child(step_header(
                if emulators_synced { "✓" } else { "2" },
                t("manage.retro.emulators_title"),
                connected && !emulators_synced,
                emulators_synced,
                Some(("retro-emulators-tip", t("manage.retro.emulators_hint"))),
                None,
                cx,
            ))
            .child(self.render_emulators(window, cx));

        h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap_3()
            .child(account_card)
            .child(emulators_card)
    }
}
