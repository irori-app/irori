//! One read-only item sheet across Appearance, Installed and the catalog.
//! Only explicit footer actions can change settings or request a package.
use super::render_helpers::{self, ActionCtx};
use crate::{
    consent_modal::open_permissions_modal,
    model::{capability_items, status_label_key},
    slots_prefs,
};
use gpui_kit::assets::IconName as I;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_extensions::InstalledExtensionInfo;
use irori_packs::{
    AddonKind, InstalledPack, PackTarget, RootPayload, VerifiedCatalog,
    catalog::types::ReleaseDetails,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, Pill, PillTone, modal_footer, muted_sm,
    open_modal_shell, status_banner,
};
use irori_ui::i18n::{language, t, t_args};
use std::{rc::Rc, sync::Arc};

#[path = "catalog_details/thumbnail.rs"]
mod thumbnail;

type Actions = Rc<dyn Fn(&App) -> Vec<AnyElement>>;
type Preview = Rc<dyn Fn(&App) -> AnyElement>;

struct Sheet {
    id: String,
    title: String,
    version: String,
    author: String,
    description: String,
    kind: AddonKind,
    details: ReleaseDetails,
    preview: Preview,
    access: String,
    diagnostic: Option<String>,
    origin: SharedString,
    revoked: bool,
}

fn text(value: &str) -> SharedString {
    let value = value.trim();
    if value.is_empty() {
        t("manage.addons.details.absent")
    } else {
        SharedString::from(value.to_owned())
    }
}

fn field(label: SharedString, value: SharedString, cx: &App) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(muted_sm(label, cx))
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .w_full()
                .min_w_0()
                .child(value),
        )
        .into_any_element()
}

impl Sheet {
    fn render(&self, cx: &App) -> AnyElement {
        let mut meta = h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(Pill::neutral(self.origin.clone()))
            .child(Pill::neutral(text(&self.version)).mono());
        if !self.author.trim().is_empty() {
            meta = meta.child(muted_sm(render_helpers::author_copy(&self.author), cx));
        }
        let mut col = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .debug_selector(|| "addon-details".into())
            .child((self.preview)(cx))
            .child(meta)
            .child(muted_sm(self.id.clone(), cx).min_w_0().truncate());
        if !self.description.trim().is_empty() {
            col = col.child(div().text_sm().child(self.description.clone()));
        }
        if !self.details.changes.trim().is_empty() {
            col = col.child(field(
                t("manage.updates.release_notes"),
                text(&self.details.changes),
                cx,
            ));
        }
        let dependencies = self.details.dependencies.join(" · ");
        col = col.child(field(
            t("settings.addons.action.permissions"),
            text(&self.access),
            cx,
        ));
        for (label, value) in [
            (t("settings.game.section.wine"), &self.details.compatibility),
            (t("addons.label.license"), &self.details.license),
            (t("manage.addons.details.dependencies"), &dependencies),
        ] {
            if !value.trim().is_empty() {
                col = col.child(field(label, text(value), cx));
            }
        }
        if let Some(data) = self.diagnostic.clone() {
            col = col.child(
                CapsuleBtn::outline("addon-details-copy", t("manage.addons.details.copy"))
                    .with_icon(I::Copy)
                    .debug("addon-details-copy")
                    .on_press(move |_, w, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(data.clone()));
                        irori_ui::toast::notify_success(t("ui.logs.copied"), w, cx);
                    }),
            );
        }
        col.into_any_element()
    }

    fn show_details(self, actions: Actions, window: &mut Window, cx: &mut App) {
        let icon = if self.kind == AddonKind::Extension {
            I::Puzzle
        } else {
            I::Palette
        };
        let tone = if self.revoked {
            PillTone::Danger
        } else {
            PillTone::Primary
        };
        let spec = ModalShellSpec {
            title: text(&self.title),
            icon: Some((icon, tone)),
            width_rems: 36.,
            scroll: Some(("addon-details-body".into(), 31.)),
            on_close: None,
        };
        open_modal_shell(
            spec,
            Rc::new(move |_, cx| self.render(cx)),
            Some(Rc::new(move |_, cx| {
                let mut buttons = vec![
                    CapsuleBtn::ghost(
                        "addon-preview-close",
                        t("manage.addons.catalog.preview_close"),
                    )
                    .on_press(|_, w, cx| w.close_dialog(cx))
                    .into_any_element(),
                ];
                buttons.extend(actions(cx));
                modal_footer(None, buttons, cx)
            })),
            window,
            cx,
        );
    }
}

pub(crate) fn open_listing(
    id: String,
    catalog: Option<Arc<VerifiedCatalog>>,
    root: Option<RootPayload>,
    release: crate::state::catalog_state::Release,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((catalog, e)) = catalog.and_then(|c| {
        let entry = c.payload.find_pack(&id)?.clone();
        Some((c, entry))
    }) else {
        irori_ui::toast::notify_info(
            t_args("manage.addons.catalog.preview_not_loaded", &[("id", &id)]),
            window,
            cx,
        );
        return;
    };
    let lang = language();
    let critical =
        irori_packs::find_critical_revocation(&e.id, &e.version, &catalog.payload.revoked).cloned();
    let revoked = critical.is_some();
    let details = e.details.clone().unwrap_or_default();
    let access = match e.kind {
        AddonKind::Pack => t("settings.addons.perm.none").to_string(),
        AddonKind::Extension => {
            let mut lines = Vec::new();
            if !details.permission_purpose.trim().is_empty() {
                lines.push(details.permission_purpose.clone());
            }
            if let Some(p) = e.permissions.as_deref() {
                lines.extend(permission_lines(p, &p.hosts));
            }
            lines.push(t("manage.addons.details.review").to_string());
            lines.join("\n")
        }
    };
    let card = e.clone();
    let source = irori_extensions::catalog_download::display_origin(&e.download_url);
    let preview = Rc::new(move |cx: &App| {
        let mut col = v_flex().gap_2().w_full();
        if card.seed.is_some() {
            col = col.child(render_helpers::render_entry_header_strip(&card, cx));
        }
        col = col.child(render_helpers::render_badges_row(&card, false));
        if let Some(origin) = &source {
            col = col.child(muted_sm(origin.clone(), cx).min_w_0().truncate());
        }
        if let Some(r) = critical.as_ref() {
            let msg = render_helpers::revocation_copy(true, &card.id, &card.version, &r.reason);
            col = col.child(status_banner(
                "addon-preview-revoked".into(),
                I::ShieldAlert,
                PillTone::Danger,
                msg,
                None,
                cx,
            ));
        }
        col.into_any_element()
    });
    let sheet = Sheet {
        id,
        title: irori_packs::resolve_localized(&e.name, &e.l10n, &lang, |l| l.name.as_deref())
            .to_owned(),
        version: e.version.clone(),
        author: e.author.clone(),
        kind: e.kind,
        description: irori_packs::resolve_localized(&e.description, &e.l10n, &lang, |l| {
            l.description.as_deref()
        })
        .to_owned(),
        details,
        access,
        preview,
        diagnostic: None,
        origin: format!(
            "{} · {} B",
            t("manage.addons.details.verified"),
            irori_ui::i18n::format_int(e.size_bytes)
        )
        .into(),
        revoked,
    };
    let apply = irori_ui::hooks::pack_apply_callbacks(cx);
    sheet.show_details(
        Rc::new(move |cx| {
            let context = ActionCtx {
                is_critical: revoked,
                trial: crate::trial_bar::current_trial_state(cx),
                catalog: Some(catalog.clone()),
                trust_root: root.clone(),
                pack_apply: apply.clone(),
                view: None,
                in_dialog: true,
                release,
            };
            render_helpers::build_entry_actions(&e, context)
        }),
        window,
        cx,
    );
}

/// Diagnostics are built from counts and known labels, never a sanitized
/// rendering of a grant, exception, arbitrary manifest or filesystem path.
fn extension_report(ext: &InstalledExtensionInfo) -> String {
    let perms = &ext.manifest.permissions;
    serde_json::json!({
        "kind":"extension","manifest":ext.manifest.manifest_version,
        "state":status_label_key(&ext.status),"enabled":ext.enabled,
        "effective_hosts":ext.effective_hosts().len(),"requested_hosts":perms.hosts.len(),
        "ui_slots":perms.ui_slots.len(),"permissions":capability_items(perms,None).iter().map(|item|item.key).collect::<Vec<_>>(),
        "pending":ext.pending_upgrade.is_some(),"suppressed":ext.suppressed,
    }).to_string()
}

pub(crate) fn permission_lines(
    p: &irori_extensions::ExtensionPermissions,
    hosts: &[String],
) -> Vec<String> {
    let mut lines = capability_items(p, None)
        .into_iter()
        .map(|a| t(a.key).to_string())
        .collect::<Vec<_>>();
    if !p.ui_slots.is_empty() {
        lines.push(
            t_args(
                "settings.addons.perm.ui_slots",
                &[("slots", &p.ui_slots.join(", "))],
            )
            .to_string(),
        );
    }
    if !p.peers.is_empty() {
        lines.push(
            t_args(
                "settings.addons.perm.peers",
                &[("peers", &p.peers.join(", "))],
            )
            .to_string(),
        );
    }
    if !p.fs_read_roots.is_empty() {
        lines.push(
            t_args(
                "settings.addons.perm.fs_roots",
                &[("roots", &p.fs_read_roots.join(", "))],
            )
            .to_string(),
        );
    }
    if !p.launch_uri_schemes.is_empty() {
        lines.push(
            t_args(
                "settings.addons.perm.uri_schemes",
                &[("schemes", &p.launch_uri_schemes.join(", "))],
            )
            .to_string(),
        );
    }
    for host in hosts {
        lines.push(t_args("settings.addons.perm.host", &[("host", host)]).to_string());
    }
    if lines.is_empty() {
        lines.push(t("settings.addons.perm.none").to_string());
    }
    lines
}

pub(crate) fn extension(ext: InstalledExtensionInfo, window: &mut Window, cx: &mut App) {
    let p = &ext.manifest.permissions;
    let lines = permission_lines(p, &ext.effective_hosts());
    let key = if matches!(ext.status, irori_extensions::ExtensionStatus::Active)
        && irori_ui::backend(cx).ext_host.host_failure().is_some()
    {
        "addons.mix.missing"
    } else {
        status_label_key(&ext.status)
    };
    let sheet = Sheet {
        id: ext.manifest.id.clone(),
        title: ext.manifest.name.clone(),
        kind: AddonKind::Extension,
        version: ext.manifest.version.clone(),
        author: String::new(),
        description: crate::view::runtime::destinations(&ext.manifest),
        details: ReleaseDetails {
            compatibility: format!("API {}", ext.manifest.api_version),
            ..Default::default()
        },
        origin: if ext.bundle_dir.as_os_str().is_empty() {
            SharedString::new_static("--ext-dev")
        } else if ext.grant.as_ref().is_some_and(|grant| {
            grant.catalog_zip_sha256.is_some()
                && grant.bundle_sha256 == ext.bundle_sha256
                && grant.version == ext.manifest.version
        }) {
            t("manage.addons.details.verified")
        } else {
            t("settings.addons.status.installed")
        },
        access: lines.join("\n"),
        revoked: false,
        diagnostic: Some(extension_report(&ext)),
        preview: Rc::new(move |_| Pill::neutral(t(key)).into_any_element()),
    };
    let configurable = ext.manifest.options.is_some()
        && !ext.bundle_dir.as_os_str().is_empty()
        && ext.grant.is_some()
        && !ext.suppressed
        && !matches!(ext.status, irori_extensions::ExtensionStatus::GrantError(_));
    sheet.show_details(
        Rc::new(move |_| {
            let ext = ext.clone();
            let mut actions = Vec::new();
            if configurable {
                let manifest = ext.manifest.clone();
                actions.push(
                    CapsuleBtn::outline("addon-customize", t("settings.pref.customize"))
                        .debug("addon-customize")
                        .on_press(move |_, w, cx| {
                            let m = manifest.clone();
                            render_helpers::dispatch_action(true, w, cx, move |w, cx| {
                                crate::author_options::extension(m, w, cx)
                            });
                        })
                        .into_any_element(),
                );
            }
            actions.push(
                CapsuleBtn::primary(
                    "addon-details-access",
                    t("settings.addons.action.permissions"),
                )
                .debug("addon-details-access")
                .on_press(move |_, w, cx| {
                    let ext = ext.clone();
                    render_helpers::dispatch_action(true, w, cx, move |w, cx| {
                        open_permissions_modal(
                            ext,
                            Rc::new(|_, cx| crate::view::notify_addons_changed(cx)),
                            w,
                            cx,
                        )
                    });
                })
                .into_any_element(),
            );
            actions
        }),
        window,
        cx,
    );
}

pub(crate) fn pack(pack: &InstalledPack, window: &mut Window, cx: &mut App) {
    let revision = irori_ui::backend(cx).packs.inventory_revision();
    let m = &pack.manifest;
    let id = m.id.clone();
    let primary = irori_packs::composition::PrimarySelection::new(m);
    let lang = language();
    let thumbnail =
        thumbnail::Thumbnail::preview(pack, irori_ui::backend(cx).packs.clone(), window, cx);
    let targets = m
        .targets
        .iter()
        .map(|v| match v {
            PackTarget::Desktop => t("manage.addons.catalog.badge_desktop"),
            PackTarget::Bigpicture => t("manage.addons.catalog.badge_bigpicture"),
        })
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    let diag = serde_json::json!({"kind":"pack","manifest":m.manifest_version,"targets":m.targets,
        "palette":m.bigpicture_seed().is_some(),"fonts":m.assets.fonts.len()});
    let sheet = Sheet {
        id: id.clone(),
        title: m.localized_name(&lang).to_owned(),
        description: m.localized_description(&lang).to_owned(),
        kind: AddonKind::Pack,
        version: m.version.clone(),
        author: m.author.clone(),
        details: ReleaseDetails {
            license: m.license.clone(),
            compatibility: format!("v{}  {}", m.manifest_version, targets.join(" · ")),
            ..Default::default()
        },
        origin: t("settings.addons.status.installed"),
        revoked: false,
        access: t("settings.addons.perm.none").to_string(),
        diagnostic: Some(diag.to_string()),
        preview: Rc::new(move |_| thumbnail.clone().into_any_element()),
    };
    let configurable = m.options.is_some();
    sheet.show_details(
        Rc::new(move |cx| {
            let b = irori_ui::backend(cx);
            let blocked = b.boot_guard.is_suppressed() || revision != b.packs.inventory_revision();
            let primary = primary.clone();
            let mut actions = Vec::new();
            if configurable {
                let theme = id.clone();
                actions.push(
                    CapsuleBtn::outline("addon-customize", t("settings.pref.customize"))
                        .debug("addon-customize")
                        .off(blocked)
                        .on_press(move |_, w, cx| {
                            let b = irori_ui::backend(cx);
                            w.close_dialog(cx);
                            if !b.boot_guard.is_suppressed()
                                && revision == b.packs.inventory_revision()
                            {
                                crate::author_options::pack(theme.clone(), None, w, cx);
                            }
                        })
                        .into_any_element(),
                );
            }
            actions.push(
                CapsuleBtn::primary("addon-details-apply", t("settings.addons.action.apply"))
                    .debug("addon-details-apply")
                    .off(blocked)
                    .on_press(move |_, w, cx| {
                        let b = irori_ui::backend(cx);
                        if revision != b.packs.inventory_revision() || b.boot_guard.is_suppressed()
                        {
                            w.close_dialog(cx);
                            return;
                        }
                        let mut slots = b.settings.app().ui.pack_slots.clone();
                        primary.apply(&mut slots);
                        w.close_dialog(cx);
                        slots_prefs::apply_pack_slots_live(
                            &b,
                            irori_ui::hooks::pack_apply_callbacks(cx),
                            slots,
                            w,
                            cx,
                        );
                    })
                    .into_any_element(),
            );
            actions
        }),
        window,
        cx,
    );
}

pub(crate) fn button(id: &str, on_open: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    let tag = format!("addon-details-{id}");
    CapsuleBtn::new(
        ElementId::Name(tag.clone().into()),
        irori_ui::components::CapsuleBtnVariant::Ghost,
    )
    .btn_icon(I::Info)
    .tip_a11y(t("settings.detail_rows.group_details"))
    .xs()
    .debug(tag)
    .on_press(move |_, w, cx| on_open(w, cx))
    .into_any_element()
}

#[cfg(test)]
#[path = "catalog_details_tests.rs"]
mod detail_tests;
