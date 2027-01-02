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

fn header_card(
    name: &str,
    version: &str,
    ext_id: Option<&str>,
    sha256: &str,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    let hash = t_args(
        "settings.addons.consent.sha256",
        &[("hash", &short_sha256(sha256))],
    );
    let meta: AnyElement = match ext_id {
        Some(id) => h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(c.muted)
            .child(div().font_family(mono.clone()).child(id.to_owned()))
            .child(div().child("·"))
            .child(div().font_family(mono).child(hash))
            .into_any_element(),
        None => div()
            .text_xs()
            .text_color(c.muted)
            .font_family(mono)
            .child(hash)
            .into_any_element(),
    };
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
                        .child(name.to_owned()),
                )
                .child(Pill::neutral(format!("v{version}").into()).mono()),
        )
        .child(meta)
        .into_any_element()
}

fn boxed_section(heading_key: &str, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    v_flex()
        .w_full()
        .gap_1p5()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(c.muted)
                .child(t(heading_key)),
        )
        .child(
            surface_box(cx)
                .overflow_hidden()
                .child(divided_stack(rows, cx)),
        )
        .into_any_element()
}

fn perm_row_with_new(
    icon: IconName,
    icon_color: gpui_kit::Hsla,
    label: SharedString,
    truncate: bool,
    is_new: bool,
) -> AnyElement {
    let label_el = div()
        .text_xs()
        .min_w_0()
        .when(truncate, |d| d.truncate())
        .child(label);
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
                    Icon::new(icon)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(icon_color),
                )
                .child(label_el),
        )
        .when(is_new, |r| {
            r.child(Pill::tonal(
                t("settings.addons.consent.new_badge"),
                PillTone::Warning,
            ))
        })
        .into_any_element()
}

pub(crate) fn extra_perm_entries(
    perms: &irori_extensions::ExtensionPermissions,
    include_peers: bool,
) -> Vec<(IconName, SharedString)> {
    let mut out = Vec::new();
    if include_peers && !perms.peers.is_empty() {
        out.push((
            IconName::ExternalLink,
            t_args(
                "settings.addons.perm.peers",
                &[("peers", &perms.peers.join(", "))],
            ),
        ));
    }
    if !perms.fs_read_roots.is_empty() {
        out.push((
            IconName::FolderOpen,
            t_args(
                "settings.addons.perm.fs_roots",
                &[("roots", &perms.fs_read_roots.join(", "))],
            ),
        ));
    }
    if !perms.launch_uri_schemes.is_empty() {
        out.push((
            IconName::ExternalLink,
            t_args(
                "settings.addons.perm.uri_schemes",
                &[("schemes", &perms.launch_uri_schemes.join(", "))],
            ),
        ));
    }
    if !perms.ui_slots.is_empty() {
        out.push((
            IconName::LayoutGrid,
            t_args(
                "settings.addons.perm.ui_slots",
                &[("slots", &perms.ui_slots.join(", "))],
            ),
        ));
    }
    out
}

fn push_extra_perm_rows(
    rows: &mut Vec<AnyElement>,
    perms: &irori_extensions::ExtensionPermissions,
    include_peers: bool,
    cx: &App,
) {
    for (icon, label) in extra_perm_entries(perms, include_peers) {
        rows.push(simple_perm_row(icon, label, cx));
    }
    if rows.is_empty() {
        rows.push(simple_perm_row(
            IconName::ShieldCheck,
            t("settings.addons.perm.none"),
            cx,
        ));
    }
}

fn render_consent_body(report: &ExtensionConsentReport, mode: ConsentMode, cx: &App) -> AnyElement {
    let mut col = v_flex().w_full().gap_3().child(header_card(
        &report.name,
        &report.version,
        Some(&report.ext_id),
        &report.bundle_sha256,
        cx,
    ));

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
    col.child(boxed_section(
        "settings.addons.consent.permissions_heading",
        perm_rows,
        cx,
    ))
    .into_any_element()
}

fn render_consent_permission_rows(report: &ExtensionConsentReport, cx: &App) -> Vec<AnyElement> {
    let c = UiColors::of(cx);
    let caps = capability_items(&report.permissions, report.diff.as_ref());
    let mut perm_rows: Vec<AnyElement> = caps
        .iter()
        .map(|item| {
            perm_row_with_new(
                if item.elevated {
                    IconName::ShieldAlert
                } else {
                    IconName::Check
                },
                if item.elevated { c.warning } else { c.muted },
                t(item.key),
                false,
                item.is_new,
            )
        })
        .collect();

    let added_hosts = report
        .diff
        .as_ref()
        .map(|d| d.added_hosts.as_slice())
        .unwrap_or(&[]);
    for host in &report.permissions.hosts {
        let is_new = added_hosts.iter().any(|h| h.eq_ignore_ascii_case(host));
        perm_rows.push(perm_row_with_new(
            IconName::Globe,
            c.info,
            t_args("settings.addons.perm.host", &[("host", host)]),
            true,
            is_new,
        ));
    }
    push_extra_perm_rows(&mut perm_rows, &report.permissions, true, cx);
    perm_rows
}

fn simple_perm_row(icon: IconName, label: SharedString, cx: &App) -> AnyElement {
    perm_row_with_new(icon, UiColors::of(cx).muted, label, false, false)
}

/// Interactive permissions inspection, per-host revocation, and undo ledger view.
struct PermissionsModalView {
    info: InstalledExtensionInfo,
    busy_host: Option<String>,
    undo_labels: Vec<String>,
    on_changed: OnAddonsChanged,
}

async fn load_undo_labels(ext_id: String) -> Vec<String> {
    let path = irori_core::Paths::get()
        .config
        .join("extensions")
        .join(irori_core::paths::sanitize(&ext_id))
        .join("undo.json");
    let Ok(raw) = tokio::fs::read_to_string(path).await else {
        return Vec::new();
    };
    serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v.get("entries")?.as_array().cloned())
        .into_iter()
        .flatten()
        .rev()
        .filter_map(|e| e.get("label")?.as_str().map(str::to_owned))
        .take(10)
        .collect()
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
        irori_ui::state::complete_in(window, cx, task, move |this, res, window, cx| {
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
    }
}

impl Render for PermissionsModalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let perms = &self.info.manifest.permissions;
        let grant = self.info.grant.as_ref();
        let caps = capability_items(perms, None);

        let mut col = v_flex().w_full().gap_3().child(header_card(
            &self.info.manifest.name,
            &self.info.manifest.version,
            None,
            &self.info.bundle_sha256,
            cx,
        ));

        if !perms.peers.is_empty() {
            let peers = perms.peers.join(", ");
            col = col.child(simple_perm_row(
                IconName::ExternalLink,
                t_args("settings.addons.perm.peers", &[("peers", &peers)]),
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
            col = col.child(boxed_section(
                "settings.addons.perms.hosts_heading",
                host_rows,
                cx,
            ));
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
        push_extra_perm_rows(&mut cap_rows, perms, false, cx);

        let undo_section = (!self.undo_labels.is_empty()).then(|| {
            let rows = self
                .undo_labels
                .iter()
                .map(|lbl| simple_perm_row(IconName::Undo2, lbl.clone().into(), cx))
                .collect();
            boxed_section("settings.addons.perms.undo_heading", rows, cx)
        });
        col.child(boxed_section(
            "settings.addons.perms.capabilities_heading",
            cap_rows,
            cx,
        ))
        .children(undo_section)
        .children(crate::slot_host::desk_keys::render_declarative_keybindings(
            &self.info.manifest.id,
            cx,
        ))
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
    let ext_id = info.manifest.id.clone();
    let view = cx.new(|_| PermissionsModalView {
        info,
        busy_host: None,
        undo_labels: Vec::new(),
        on_changed,
    });
    let task = irori_ui::run(cx, async move { Ok(load_undo_labels(ext_id).await) });
    let weak = view.downgrade();
    crate::view::actions::complete_window(window, cx, task, move |res, _, cx| {
        if let Ok(labels) = res
            && !labels.is_empty()
            && let Err(e) = weak.update(cx, |this, cx| {
                this.undo_labels = labels;
                cx.notify();
            })
        {
            tracing::debug!("permissions modal closed before undo load: {e:#}");
        }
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
            crate::view::actions::complete_window(w, cx, task, move |result, w, cx| {
                match result {
                    Ok(()) if approve => {
                        notify_success(t("settings.addons.toast.upgrade_applied"), w, cx)
                    }
                    Ok(()) => {}
                    Err(e) => notify_error(t("settings.addons.toast.install_failed"), &e, w, cx),
                }
                if let Some(done) = done {
                    done(w, cx);
                }
            });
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
