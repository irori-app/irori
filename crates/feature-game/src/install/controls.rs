//! Platform and account capsule rail selectors for [`InstallSheet`].

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, Role, SharedString,
    Styled, Window, div,
};
use irori_core::InstallPlatform;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::InstallSheet;
use crate::i18n::platform_label;

type RailPickFn = Box<dyn Fn(&mut InstallSheet, &mut Window, &mut Context<InstallSheet>)>;

struct RailOption {
    icon: Option<IconName>,
    label: SharedString,
    active: bool,
    on_pick: RailPickFn,
}

fn capsule_rail_row(
    debug_id: Option<&'static str>,
    id_prefix: &'static str,
    icon: IconName,
    heading: SharedString,
    hint: Option<(&'static str, SharedString)>,
    options: Vec<RailOption>,
    cx: &mut Context<InstallSheet>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let active_bg = c.primary.opacity(0.16);
    let active_border = c.primary.opacity(0.65);
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let hover_bg = c.secondary.opacity(0.8);

    let buttons = options.into_iter().enumerate().map(|(ix, opt)| {
        let on_pick = std::rc::Rc::new(opt.on_pick);
        let on_action = std::rc::Rc::clone(&on_pick);
        h_flex()
            .id((id_prefix, ix))
            .role(Role::Button)
            .keyboard_focusable(cx)
            .cursor_pointer()
            .items_center()
            .justify_center()
            .gap_1p5()
            .px_3()
            .py_1()
            .rounded_full()
            .border_1()
            .text_xs()
            .when(opt.active, |el| {
                el.bg(active_bg)
                    .border_color(active_border)
                    .text_color(active_fg)
                    .font_semibold()
            })
            .when(!opt.active, |el| {
                el.border_color(gpui_kit::transparent_black())
                    .text_color(c.muted)
                    .hover(move |s| s.bg(hover_bg).text_color(c.fg))
            })
            .when_some(opt.icon, |el, ic| el.child(Icon::new(ic).xsmall()))
            .child(opt.label)
            .on_action(cx.listener(move |this, _: &Confirm, w, cx| on_action(this, w, cx)))
            .on_click(cx.listener(move |this, _, w, cx| on_pick(this, w, cx)))
    });

    h_flex()
        .when_some(debug_id, |el, sel| el.debug_selector(move || sel.into()))
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .flex_wrap()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).small().text_color(c.muted))
                .child(div().text_sm().font_semibold().child(heading))
                .when_some(hint, |row, (hid, tip)| {
                    row.child(
                        div()
                            .id(hid)
                            .text_color(c.muted)
                            .hover(move |s| s.text_color(c.fg))
                            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                            .child(Icon::new(IconName::Info).xsmall()),
                    )
                }),
        )
        .child(
            h_flex()
                .p_0p5()
                .gap_0p5()
                .rounded_full()
                .bg(c.secondary.opacity(0.55))
                .border_1()
                .border_color(c.hairline)
                .children(buttons),
        )
        .into_any_element()
}

impl InstallSheet {
    fn platform_chip_label(platform: InstallPlatform) -> (IconName, SharedString) {
        let native = irori_core::HostPlatform::current().native();
        let label = platform_label(platform);
        match platform {
            InstallPlatform::Linux | InstallPlatform::Mac if platform == native => {
                let icon = if platform == InstallPlatform::Linux {
                    IconName::Terminal
                } else {
                    IconName::Monitor
                };
                (icon, t_args("game.install.native", &[("platform", &label)]))
            }
            InstallPlatform::Windows if platform.needs_wine() => {
                (IconName::AppWindow, t("game.install.windows_wine"))
            }
            InstallPlatform::Windows => (IconName::AppWindow, label),
            InstallPlatform::Browser => (IconName::Globe, label),
            _ => (IconName::Monitor, label),
        }
    }

    pub(super) fn render_platform(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.id.runner == irori_core::Runner::Emulation
            || self.platforms.len() < 2
            || self.is_modify()
        {
            return None;
        }
        let options = self
            .platforms
            .iter()
            .map(|&p| {
                let (icon, label) = Self::platform_chip_label(p);
                RailOption {
                    icon: Some(icon),
                    label,
                    active: p == self.platform,
                    on_pick: Box::new(move |this, w, cx| this.set_platform(p, w, cx)),
                }
            })
            .collect();
        Some(capsule_rail_row(
            None,
            "install-platform-opt",
            IconName::Gamepad2,
            t("game.common.platform"),
            None,
            options,
            cx,
        ))
    }

    /// Which account installs a game several accounts own. Updates and
    /// launches use the same account afterwards.
    pub(super) fn render_account(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.owners.is_empty() {
            return None;
        }
        let options = self
            .owners
            .iter()
            .map(|(id, name)| {
                let pick = id.clone();
                RailOption {
                    icon: None,
                    label: name.clone().into(),
                    active: self.account.as_ref() == Some(id),
                    on_pick: Box::new(move |this, _, cx| {
                        this.account = Some(pick.clone());
                        cx.notify();
                    }),
                }
            })
            .collect();
        Some(capsule_rail_row(
            Some("install-account"),
            "install-account-opt",
            IconName::Users,
            t("game.info.account"),
            Some(("install-account-hint", t("game.install.account_hint"))),
            options,
            cx,
        ))
    }
}
