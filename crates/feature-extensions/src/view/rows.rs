//! Row renderers for installed Functional Extensions and Theme & Layout Packs
//! inside [`AddonsView`].

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, Styled as _, div, rems,
};
use irori_extensions::{ExtensionStatus, InstalledExtensionInfo};
use irori_packs::InstalledPack;
use irori_ui::components::{CAPSULE_RADIUS, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use crate::consent_modal::open_permissions_modal;
use crate::model::{pack_targets_bigpicture, pack_targets_desktop, status_label_key};

use super::AddonsView;

impl AddonsView {
    fn extension_name(
        &self,
        ext: &InstalledExtensionInfo,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_id = ext.manifest.id.clone();
        let item = ext.clone();
        Button::new(ElementId::Name(format!("extension-name-{ix}").into()))
            .ghost()
            .small()
            .label(ext.manifest.name.clone())
            .on_click(cx.listener(move |this, _, w, cx| {
                this.selected = Some(selected_id.clone());
                cx.notify();
                if this.tab != crate::model::AddonsTab::Extensions
                    || crate::slots_prefs::viewport_width_rems(w) < 67.
                {
                    crate::catalog::details::extension(item.clone(), w, cx);
                }
            }))
            .into_any_element()
    }

    pub(super) fn render_extension_row(
        &self,
        ext: &InstalledExtensionInfo,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let is_store = ext.manifest.permissions.store_adapter;
        let blocked = matches!(ext.status, ExtensionStatus::Active)
            && irori_ui::backend(cx).ext_host.host_failure().is_some();
        let tone = match &ext.status {
            ExtensionStatus::Active if blocked => PillTone::Warning,
            ExtensionStatus::Active => PillTone::Success,
            ExtensionStatus::Disabled => PillTone::Neutral,
            ExtensionStatus::PendingUpgrade | ExtensionStatus::Suppressed => PillTone::Warning,
            ExtensionStatus::AutoDisabled | ExtensionStatus::GrantError(_) => PillTone::Danger,
        };
        let accent = if is_store { c.primary } else { c.info };
        let busy = self.busy_id.as_deref() == Some(ext.manifest.id.as_str());
        let host_count = ext.effective_hosts().len();
        let revoked_count = ext.grant.as_ref().map_or(0, |g| g.revoked_hosts.len());
        let info = ext.clone();
        let ext_for_toggle = ext.clone();
        let ext_for_perms = ext.clone();
        let ext_for_upgrade = ext.clone();
        let ext_for_reset = ext.clone();
        let ext_for_uninstall = ext.clone();
        let on_changed = self.reload_callback(cx);

        h_flex()
            .w_full()
            .px_4()
            .py_3()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(icon_halo(
                        if is_store {
                            IconName::Store
                        } else {
                            IconName::Puzzle
                        },
                        accent,
                        rems(2.25),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(self.extension_name(ext, ix, cx))
                                    .child(Pill::tonal(
                                        t(if is_store {
                                            "settings.addons.kind.store_adapter"
                                        } else {
                                            "settings.addons.kind.extension"
                                        }),
                                        if is_store {
                                            PillTone::Primary
                                        } else {
                                            PillTone::Info
                                        },
                                    ))
                                    .child(Pill::tonal(
                                        if blocked {
                                            t("addons.mix.missing")
                                        } else {
                                            t(status_label_key(&ext.status))
                                        },
                                        tone,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .child(super::runtime::destinations(&ext.manifest)),
                                    )
                                    .when(host_count > 0 || revoked_count > 0, |row| {
                                        let label = if host_count == 1 {
                                            t("settings.addons.hosts_count_one")
                                        } else {
                                            t_args(
                                                "settings.addons.hosts_count_other",
                                                &[("count", &host_count.to_string())],
                                            )
                                        };
                                        row.child(div().child("·")).child(label)
                                    }),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(crate::catalog::details::button(
                        &format!("ext-{ix}"),
                        move |w, cx| crate::catalog::details::extension(info.clone(), w, cx),
                    ))
                    .when(ext.pending_upgrade.is_some(), |row| {
                        row.child(
                            Button::new(ElementId::Name(
                                format!("addon-review-upgrade-{ix}").into(),
                            ))
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.addons.action.review_upgrade"))
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    this.review_pending_upgrade(&ext_for_upgrade, w, cx);
                                },
                            )),
                        )
                    })
                    .when(ext.auto_disabled, |row| {
                        row.child(
                            Button::new(ElementId::Name(format!("addon-reset-ks-{ix}").into()))
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::RotateCcw)
                                .label(t("settings.addons.action.reset"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.reset_kill_switch(&ext_for_reset, w, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(ElementId::Name(format!("addon-perms-{ix}").into()))
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Shield)
                            .label(t("settings.addons.action.permissions"))
                            .on_click(move |_, w, cx| {
                                open_permissions_modal(
                                    ext_for_perms.clone(),
                                    Rc::clone(&on_changed),
                                    w,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Switch::new(ElementId::Name(format!("addon-toggle-{ix}").into()))
                            .checked(ext.enabled && !ext.auto_disabled)
                            .disabled(busy || self.snapshot.suppressed)
                            .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                this.toggle_extension(&ext_for_toggle, *checked, w, cx);
                            })),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("addon-uninstall-ext-{ix}").into()))
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Trash)
                            .tooltip(t("settings.addons.action.uninstall"))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.confirm_uninstall_extension(&ext_for_uninstall, w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_pack_row(
        &self,
        pack: &InstalledPack,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let info = pack.clone();
        let c = UiColors::of(cx);
        let active = self.snapshot.is_pack_active(&pack.manifest.id);
        let pack_id = pack.manifest.id.clone();
        let pack_name = pack.manifest.name.clone();
        let pack_for_uninstall = pack.clone();

        h_flex()
            .w_full()
            .px_4()
            .py_3()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(icon_halo(IconName::Palette, c.primary, rems(2.25), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .min_w_0()
                                            .truncate()
                                            .child(pack.manifest.name.clone()),
                                    )
                                    .child(
                                        Pill::neutral(format!("v{}", pack.manifest.version).into())
                                            .mono(),
                                    )
                                    .when(pack_targets_desktop(pack), |row| {
                                        row.child(Pill::neutral(t(
                                            "settings.addons.target.desktop",
                                        )))
                                    })
                                    .when(pack_targets_bigpicture(pack), |row| {
                                        row.child(Pill::neutral(t(
                                            "settings.addons.target.bigpicture",
                                        )))
                                    })
                                    .when(active, |row| {
                                        row.child(Pill::tonal(
                                            t("settings.addons.status.active"),
                                            PillTone::Success,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .min_w_0()
                                    .truncate()
                                    .child(pack.manifest.id.clone()),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(crate::catalog::details::button(
                        &format!("pack-{ix}"),
                        move |w, cx| crate::catalog::details::pack(&info, w, cx),
                    ))
                    .child(if active {
                        Button::new(ElementId::Name(format!("addon-pack-reset-{ix}").into()))
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.addons.action.deactivate"))
                            .on_click(cx.listener(|this, _, w, cx| this.reset_active_pack(w, cx)))
                            .into_any_element()
                    } else {
                        Button::new(ElementId::Name(format!("addon-pack-apply-{ix}").into()))
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.addons.action.apply"))
                            .disabled(self.snapshot.suppressed)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.apply_pack(pack_id.clone(), pack_name.clone(), w, cx);
                            }))
                            .into_any_element()
                    })
                    .child(
                        Button::new(ElementId::Name(format!("addon-uninstall-pack-{ix}").into()))
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Trash)
                            .tooltip(t("settings.addons.action.uninstall"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.confirm_uninstall_pack(&pack_for_uninstall, w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
