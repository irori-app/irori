//! Typed permission consent review dialog (install / upgrade / dev-session)
//! and per-host permission inspection & revocation dialog.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use irori_extensions::{ExtensionConsentReport, InstalledExtensionInfo};
use irori_ui::backend;
use irori_ui::components::{
    CAPSULE_RADIUS, ModalShellSpec, Pill, PillTone, close_modal_button, divided_stack,
    modal_footer, open_modal_shell, status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::extensions_port;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::toast::{notify_error, notify_success};

use crate::model::{capability_items, short_sha256};
use crate::ops;

/// Callback invoked after consent or permission changes succeed so the parent
/// [`crate::AddonsView`] refreshes its snapshot.
pub type OnAddonsChanged = Rc<dyn Fn(&mut Window, &mut App)>;

/// Mode of the typed permission consent modal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConsentMode {
    Install,
    Upgrade,
    DevSession,
}

/// Open a plain-language typed permission consent dialog for `report`.
pub fn open_consent_modal(
    report: ExtensionConsentReport,
    mode: ConsentMode,
    on_approve: OnAddonsChanged,
    on_cancel: Option<OnAddonsChanged>,
    window: &mut Window,
    cx: &mut App,
) {
    open_review_modal(report, mode, false, on_approve, on_cancel, window, cx);
}

pub(crate) fn open_review_modal(
    report: ExtensionConsentReport,
    mode: ConsentMode,
    replacing_local: bool,
    on_approve: OnAddonsChanged,
    on_cancel: Option<OnAddonsChanged>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = match mode {
        ConsentMode::Install => t_args(
            "settings.addons.consent.install_title",
            &[("name", &report.name)],
        ),
        ConsentMode::Upgrade => t_args(
            "settings.addons.consent.upgrade_title",
            &[("name", &report.name)],
        ),
        ConsentMode::DevSession => t_args(
            "settings.addons.consent.dev_title",
            &[("name", &report.name)],
        ),
    };
    let approve_label = match mode {
        ConsentMode::Install => t("settings.addons.consent.approve_install"),
        ConsentMode::Upgrade => t("settings.addons.consent.approve_upgrade"),
        ConsentMode::DevSession => t("settings.addons.consent.approve_dev"),
    };
    let body_report = report.clone();
    let cancel_cb = on_cancel.clone();
    let approved = Rc::new(std::cell::Cell::new(false));
    let approved_on_close = Rc::clone(&approved);
    let approved_on_click = Rc::clone(&approved);

    open_modal_shell(
        ModalShellSpec {
            title,
            icon: Some((IconName::ShieldCheck, PillTone::Warning)),
            width_rems: 36.0,
            scroll: Some(("addon-consent-scroll".into(), 32.0)),
            on_close: cancel_cb.map(|cb| {
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    if !approved_on_close.get() {
                        cb(window, cx);
                    }
                }) as Rc<dyn Fn(&mut Window, &mut App)>
            }),
        },
        Rc::new(move |_, cx| {
            let body = render_consent_body(&body_report, mode, cx);
            if !replacing_local {
                return body;
            }
            v_flex()
                .gap_2()
                .child(status_banner(
                    "catalog-local-replacement".into(),
                    IconName::ShieldAlert,
                    PillTone::Warning,
                    t("manage.addons.catalog.replace_local"),
                    None,
                    cx,
                ))
                .child(body)
                .into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let approve_cb = Rc::clone(&on_approve);
            let flag = Rc::clone(&approved_on_click);
            let cancel_btn =
                close_modal_button("addon-consent-cancel", t("settings.addons.action.cancel"));
            let approve_btn = Button::new("addon-consent-approve")
                .debug_selector(|| "addon-consent-approve".into())
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::ShieldCheck)
                .label(approve_label.clone())
                .on_click(move |_, window, cx| {
                    flag.set(true);
                    window.close_dialog(cx);
                    let cb = Rc::clone(&approve_cb);
                    window.defer(cx, move |w, cx| cb(w, cx));
                })
                .into_any_element();
            modal_footer(
                Some(t("settings.addons.consent.footer_hint")),
                vec![cancel_btn, approve_btn],
                cx,
            )
        })),
        window,
        cx,
    );
}

fn render_consent_body(report: &ExtensionConsentReport, mode: ConsentMode, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();

    let mut col = v_flex().w_full().gap_3().child(
        surface_box(cx)
            .p_3()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .min_w_0()
                            .truncate()
                            .child(report.name.clone()),
                    )
                    .child(Pill::neutral(format!("v{}", report.version).into()).mono()),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(c.muted)
                    .child(div().font_family(mono.clone()).child(report.ext_id.clone()))
                    .child(div().child("·"))
                    .child(div().font_family(mono).child(t_args(
                        "settings.addons.consent.sha256",
                        &[("hash", &short_sha256(&report.bundle_sha256))],
                    ))),
            ),
    );

    if mode == ConsentMode::DevSession {
        col = col.child(status_banner(
            "addon-dev-session-note".into(),
            IconName::Info,
            PillTone::Info,
            t("settings.addons.consent.dev_ephemeral_note"),
            None,
            cx,
        ));
    } else if report.diff.as_ref().is_some_and(|d| d.is_escalation()) {
        col = col.child(status_banner(
            "addon-upgrade-escalation-note".into(),
            IconName::TriangleAlert,
            PillTone::Warning,
            t("settings.addons.consent.escalation_note"),
            None,
            cx,
        ));
    }

    col = col.child(h_flex().child(crate::help::button(crate::help::Topic::Permissions)));
    let perm_rows = render_consent_permission_rows(report, cx);

    col.child(
        v_flex()
            .w_full()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.muted)
                    .child(t("settings.addons.consent.permissions_heading")),
            )
            .child(
                surface_box(cx)
                    .overflow_hidden()
                    .child(divided_stack(perm_rows, cx)),
            ),
    )
    .into_any_element()
}

fn render_consent_permission_rows(report: &ExtensionConsentReport, cx: &App) -> Vec<AnyElement> {
    let c = UiColors::of(cx);
    let caps = capability_items(&report.permissions, report.diff.as_ref());
    let mut perm_rows: Vec<AnyElement> = Vec::new();
    for item in &caps {
        let row = h_flex()
            .w_full()
            .px_3()
            .py_2()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(if item.elevated {
                            IconName::ShieldAlert
                        } else {
                            IconName::Check
                        })
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(if item.elevated {
                            c.warning
                        } else {
                            c.muted
                        }),
                    )
                    .child(div().text_xs().min_w_0().child(t(item.key))),
            )
            .when(item.is_new, |r| {
                r.child(Pill::tonal(
                    t("settings.addons.consent.new_badge"),
                    PillTone::Warning,
                ))
            })
            .into_any_element();
        perm_rows.push(row);
    }

    if !report.permissions.hosts.is_empty() {
        let added_hosts = report
            .diff
            .as_ref()
            .map(|d| d.added_hosts.as_slice())
            .unwrap_or(&[]);
        for host in &report.permissions.hosts {
            let is_new = added_hosts.iter().any(|h| h.eq_ignore_ascii_case(host));
            perm_rows.push(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Globe)
                                    .xsmall()
                                    .flex_shrink_0()
                                    .text_color(c.info),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .min_w_0()
                                    .truncate()
                                    .child(t_args("settings.addons.perm.host", &[("host", host)])),
                            ),
                    )
                    .when(is_new, |r| {
                        r.child(Pill::tonal(
                            t("settings.addons.consent.new_badge"),
                            PillTone::Warning,
                        ))
                    })
                    .into_any_element(),
            );
        }
    }

    if !report.permissions.peers.is_empty() {
        perm_rows.push(simple_perm_row(
            IconName::ExternalLink,
            t_args(
                "settings.addons.perm.peers",
                &[("peers", &report.permissions.peers.join(", "))],
            ),
            cx,
        ));
    }
    if !report.permissions.fs_read_roots.is_empty() {
        let roots = report.permissions.fs_read_roots.join(", ");
        perm_rows.push(simple_perm_row(
            IconName::FolderOpen,
            t_args("settings.addons.perm.fs_roots", &[("roots", &roots)]),
            cx,
        ));
    }
    if !report.permissions.launch_uri_schemes.is_empty() {
        let schemes = report.permissions.launch_uri_schemes.join(", ");
        perm_rows.push(simple_perm_row(
            IconName::ExternalLink,
            t_args("settings.addons.perm.uri_schemes", &[("schemes", &schemes)]),
            cx,
        ));
    }
    if !report.permissions.ui_slots.is_empty() {
        let slots = report.permissions.ui_slots.join(", ");
        perm_rows.push(simple_perm_row(
            IconName::LayoutGrid,
            t_args("settings.addons.perm.ui_slots", &[("slots", &slots)]),
            cx,
        ));
    }

    if perm_rows.is_empty() {
        perm_rows.push(simple_perm_row(
            IconName::ShieldCheck,
            t("settings.addons.perm.none"),
            cx,
        ));
    }
    perm_rows
}

fn simple_perm_row(icon: IconName, label: SharedString, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .items_center()
        .gap_2()
        .child(Icon::new(icon).xsmall().flex_shrink_0().text_color(c.muted))
        .child(div().text_xs().flex_1().min_w_0().child(label))
        .into_any_element()
}

/// Interactive permissions inspection and per-host revocation view.
struct PermissionsModalView {
    info: InstalledExtensionInfo,
    busy_host: Option<String>,
    on_changed: OnAddonsChanged,
}

impl PermissionsModalView {
    fn toggle_host(
        &mut self,
        host: String,
        allow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_host.is_some() {
            return;
        }
        self.busy_host = Some(host.clone());
        cx.notify();
        let b = backend(cx);
        let port = extensions_port(cx);
        let ext_id = self.info.manifest.id.clone();
        let is_store = self.info.manifest.permissions.store_adapter;
        let is_enabled = self.info.enabled;
        let task = irori_ui::run(
            cx,
            ops::set_host_revoked(ext_id, host.clone(), !allow, is_store, is_enabled, b, port),
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let update_res = this.update_in(cx, |this, window, cx| {
                this.busy_host = None;
                match res {
                    Ok(grant) => {
                        this.info.grant = Some(grant);
                        let msg = if allow {
                            t_args("settings.addons.toast.host_restored", &[("host", &host)])
                        } else {
                            t_args("settings.addons.toast.host_revoked", &[("host", &host)])
                        };
                        notify_success(msg, window, cx);
                        (this.on_changed)(window, cx);
                    }
                    Err(e) => {
                        notify_error(
                            t("settings.addons.toast.host_update_failed"),
                            &e,
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
            if let Err(e) = update_res {
                tracing::debug!("permissions modal closed before host toggle finished: {e:#}");
            }
        })
        .detach();
    }
}

impl Render for PermissionsModalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let perms = &self.info.manifest.permissions;
        let grant = self.info.grant.as_ref();
        let caps = capability_items(perms, None);

        let mut col = v_flex().w_full().gap_3().child(
            surface_box(cx)
                .p_3()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .min_w_0()
                                .truncate()
                                .child(self.info.manifest.name.clone()),
                        )
                        .child(
                            Pill::neutral(format!("v{}", self.info.manifest.version).into()).mono(),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .font_family(mono)
                        .child(t_args(
                            "settings.addons.consent.sha256",
                            &[("hash", &short_sha256(&self.info.bundle_sha256))],
                        )),
                ),
        );

        if !perms.peers.is_empty() {
            col = col.child(simple_perm_row(
                IconName::ExternalLink,
                t_args(
                    "settings.addons.perm.peers",
                    &[("peers", &perms.peers.join(", "))],
                ),
                cx,
            ));
        }
        if !perms.hosts.is_empty() {
            let host_rows: Vec<AnyElement> = perms
                .hosts
                .iter()
                .enumerate()
                .map(|(ix, host)| {
                    let revoked = grant.is_some_and(|g| g.is_host_revoked(host));
                    let host_val = host.clone();
                    let switch_id = ElementId::Name(format!("addon-host-toggle-{ix}").into());
                    let busy = self.busy_host.is_some();
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::Globe)
                                        .xsmall()
                                        .flex_shrink_0()
                                        .text_color(if revoked { c.muted } else { c.info }),
                                )
                                .child(div().text_xs().min_w_0().truncate().child(host.clone())),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_2()
                                .when(revoked, |r| {
                                    r.child(Pill::tonal(
                                        t("settings.addons.perms.host_revoked_badge"),
                                        PillTone::Warning,
                                    ))
                                })
                                .child(
                                    Switch::new(switch_id)
                                        .checked(!revoked)
                                        .disabled(busy || grant.is_none())
                                        .on_click(cx.listener(
                                            move |this, checked: &bool, w, cx| {
                                                this.toggle_host(host_val.clone(), *checked, w, cx);
                                            },
                                        )),
                                ),
                        )
                        .into_any_element()
                })
                .collect();
            col = col.child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.muted)
                            .child(t("settings.addons.perms.hosts_heading")),
                    )
                    .child(
                        surface_box(cx)
                            .overflow_hidden()
                            .child(divided_stack(host_rows, cx)),
                    ),
            );
        }

        let mut cap_rows: Vec<AnyElement> = caps
            .iter()
            .map(|item| {
                simple_perm_row(
                    if item.elevated {
                        IconName::ShieldAlert
                    } else {
                        IconName::Check
                    },
                    t(item.key),
                    cx,
                )
            })
            .collect();
        if !perms.fs_read_roots.is_empty() {
            let roots = perms.fs_read_roots.join(", ");
            cap_rows.push(simple_perm_row(
                IconName::FolderOpen,
                t_args("settings.addons.perm.fs_roots", &[("roots", &roots)]),
                cx,
            ));
        }
        if !perms.launch_uri_schemes.is_empty() {
            let schemes = perms.launch_uri_schemes.join(", ");
            cap_rows.push(simple_perm_row(
                IconName::ExternalLink,
                t_args("settings.addons.perm.uri_schemes", &[("schemes", &schemes)]),
                cx,
            ));
        }
        if !perms.ui_slots.is_empty() {
            let slots = perms.ui_slots.join(", ");
            cap_rows.push(simple_perm_row(
                IconName::LayoutGrid,
                t_args("settings.addons.perm.ui_slots", &[("slots", &slots)]),
                cx,
            ));
        }
        if cap_rows.is_empty() {
            cap_rows.push(simple_perm_row(
                IconName::ShieldCheck,
                t("settings.addons.perm.none"),
                cx,
            ));
        }

        col.child(
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted)
                        .child(t("settings.addons.perms.capabilities_heading")),
                )
                .child(
                    surface_box(cx)
                        .overflow_hidden()
                        .child(divided_stack(cap_rows, cx)),
                ),
        )
    }
}

/// Open the permissions inspection & per-host revocation dialog for `info`.
pub fn open_permissions_modal(
    info: InstalledExtensionInfo,
    on_changed: OnAddonsChanged,
    window: &mut Window,
    cx: &mut App,
) {
    let title = t_args(
        "settings.addons.perms.modal_title",
        &[("name", &info.manifest.name)],
    );
    let view = cx.new(|_| PermissionsModalView {
        info,
        busy_host: None,
        on_changed,
    });
    open_modal_shell(
        ModalShellSpec {
            title,
            icon: Some((IconName::Shield, PillTone::Info)),
            width_rems: 36.0,
            scroll: Some(("addon-perms-scroll".into(), 30.0)),
            on_close: None,
        },
        Rc::new(move |_, _| view.clone().into_any_element()),
        Some(Rc::new(|_, cx| {
            modal_footer(
                None,
                vec![close_modal_button(
                    "addon-perms-close",
                    t("settings.addons.action.close"),
                )],
                cx,
            )
        })),
        window,
        cx,
    );
}

/// Catalog and installed items use identical approval and cancellation semantics.
pub(crate) fn open_pending_upgrade_consent(
    report: ExtensionConsentReport,
    on_done: Option<OnAddonsChanged>,
    window: &mut Window,
    cx: &mut App,
) {
    let handler = |approve| -> OnAddonsChanged {
        let expected = report.clone();
        let done = on_done.clone();
        Rc::new(move |w, cx| {
            let task = irori_ui::run(
                cx,
                crate::ops::resolve_pending_upgrade(
                    expected.clone(),
                    approve,
                    backend(cx),
                    extensions_port(cx),
                ),
            );
            let done = done.clone();
            w.spawn(cx, async move |cx| {
                let result = task.await;
                if let Err(e) = cx.update(|w, cx| {
                    match result {
                        Ok(()) if approve => {
                            notify_success(t("settings.addons.toast.upgrade_applied"), w, cx)
                        }
                        Ok(()) => {}
                        Err(e) => {
                            notify_error(t("settings.addons.toast.install_failed"), &e, w, cx)
                        }
                    }
                    if let Some(done) = done {
                        done(w, cx);
                    }
                }) {
                    tracing::debug!("extension review window closed: {e:#}");
                }
            })
            .detach();
        })
    };
    let approve = handler(true);
    let cancel = handler(false);
    open_consent_modal(
        report,
        ConsentMode::Upgrade,
        approve,
        Some(cancel),
        window,
        cx,
    );
}
