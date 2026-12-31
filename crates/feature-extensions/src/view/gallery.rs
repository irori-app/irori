//! First-party starter shelf. Unpack only on a click and always use regular consent.
use super::*;
use gpui_kit::{
    ElementId, SharedString,
    component::{Disableable as _, StyledExt as _},
};
use irori_extensions::InstalledExtensionInfo;
use irori_ui::theme::UiColors;
use std::path::Path;

#[derive(Clone, Copy)]
struct Edition {
    name: &'static str,
    id: &'static str,
    caption: &'static str,
    manifest: &'static str,
    script: &'static str,
}
macro_rules! edition {
    ($slug:literal, $name:literal,$caption:literal) => {
        Edition {
            name: $name,
            id: concat!("irori.", $slug),
            caption: $caption,
            manifest: include_str!(concat!(
                "../../../../examples/extensions/official/",
                $slug,
                "/extension.json"
            )),
            script: include_str!(concat!(
                "../../../../examples/extensions/official/",
                $slug,
                "/index.js"
            )),
        }
    };
}
const PICKS: [Edition; 5] = [
    edition!("pulse", "Irori Pulse", "settings.addons.workshop.pulse"),
    edition!(
        "backlog",
        "Irori Backlog",
        "settings.addons.workshop.backlog"
    ),
    edition!(
        "insights",
        "Irori Insights",
        "settings.addons.workshop.insights"
    ),
    edition!("bridge", "Irori Bridge", "settings.addons.workshop.bridge"),
    edition!(
        "community",
        "Irori Community",
        "settings.addons.workshop.community"
    ),
];
impl Edition {
    fn package(self, tmp: &Path) -> anyhow::Result<std::path::PathBuf> {
        irori_extensions::dx::projects::package_example(tmp, self.manifest, self.script)
    }
}

impl AddonsView {
    fn review_pick(&self, pick: Edition, w: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot.suppressed || self.snapshot.find_extension(pick.id).is_some() {
            return;
        }
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let consent = crate::ops::consent_store(&b);
            b.spawn_blocking(move || {
                let temp = tempfile::tempdir()?;
                let zip = pick.package(temp.path())?;
                irori_extensions::inventory::inspect_local_extension(&zip, &consent)
            })
            .await?
        });
        self.review_extension(task, w, cx);
    }
    pub(super) fn gallery(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let first = self.snapshot.extensions.is_empty() || self.tab == AddonsTab::Extensions;
        let current = self.featured.unwrap_or(if first { 0 } else { PICKS.len() });
        let mut line = h_flex().w_full().gap_1().flex_wrap().items_center().child(
            Button::new("extension-examples")
                .small()
                .ghost()
                .icon(IconName::Puzzle)
                .label(t("settings.addons.workshop.discover"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.featured = Some(if current < PICKS.len() {
                        PICKS.len()
                    } else {
                        0
                    });
                    cx.notify();
                })),
        );
        let Some(pick) = PICKS.get(current).copied() else {
            return line.into_any_element();
        };
        for (i, entry) in PICKS.iter().enumerate() {
            let mut btn = Button::new(ElementId::Name(format!("gallery-{i}").into()))
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(entry.name.trim_start_matches("Irori "));
            btn = if current == i {
                btn.outline()
            } else {
                btn.ghost()
            };
            line = line.child(btn.on_click(cx.listener(move |this, _, _, cx| {
                this.featured = Some(i);
                cx.notify();
            })));
        }
        let installed = self.snapshot.find_extension(pick.id).is_some();
        let mut title = v_flex()
            .min_w_0()
            .gap_1()
            .child(div().font_semibold().text_color(c.primary).child(pick.name))
            .child(div().text_sm().whitespace_normal().child(t(pick.caption)));
        title = title.flex_1().min_w(rems(11.));
        let action = Button::new("pick-install")
            .small()
            .outline()
            .rounded(CAPSULE_RADIUS)
            .label(t(if installed {
                "addons.label.installed_mods"
            } else {
                "manage.addons.catalog.preview_review_extension"
            }))
            .disabled(installed)
            .on_click(cx.listener(move |this, _, w, cx| this.review_pick(pick, w, cx)));
        let mut content = h_flex()
            .w_full()
            .flex_wrap()
            .gap_3()
            .items_center()
            .rounded_xl()
            .p_3()
            .bg(c.secondary);
        if wide {
            let icon = match current {
                0 => IconName::Layers,
                1 => IconName::BookOpen,
                2 => IconName::Search,
                3 => IconName::FolderOpen,
                _ => IconName::Globe,
            };
            content = content.child(irori_ui::surface::icon_halo(icon, c.primary, rems(2.5), cx));
        }
        v_flex()
            .gap_2()
            .w_full()
            .child(line)
            .child(content.child(title).child(action))
            .into_any_element()
    }
    pub(super) fn details(
        &self,
        ext: &InstalledExtensionInfo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let m = &ext.manifest;
        let mut body = v_flex()
            .w(rems(16.))
            .min_w_0()
            .rounded_xl()
            .gap_2()
            .p_3()
            .bg(c.secondary)
            .child(div().font_semibold().truncate().child(m.name.clone()))
            .child(div().text_sm().truncate().child(runtime::destinations(m)))
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .truncate()
                    .child(format!("{} · {}", m.id, m.version)),
            );
        if !m.commands.is_empty() {
            body = body.child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(t("addons.scene.block.game.menu.shortcuts")),
            );
            let available = crate::slot_host::palette_commands(cx);
            for command in &m.commands {
                body = body.child(
                    div().text_sm().truncate().child(
                        command
                            .labels
                            .get(&irori_ui::i18n::language())
                            .unwrap_or(&command.label)
                            .clone(),
                    ),
                );
                if let Some(cmd) = available
                    .iter()
                    .find(|item| item.matches_command(&m.id, &command.action_id))
                {
                    body = body.child(crate::slot_host::desk_keys::buttons(cmd, cx));
                }
            }
        }
        let details = ext.clone();
        body = body.child(
            div()
                .text_sm()
                .font_semibold()
                .child(t("settings.addons.action.permissions")),
        );
        for item in crate::model::capability_items(&m.permissions, None)
            .iter()
            .take(4)
        {
            body = body.child(div().text_sm().whitespace_normal().child(t(item.key)));
        }
        for host in ext.effective_hosts().into_iter().take(3) {
            body = body.child(div().text_xs().truncate().child(host));
        }
        let label: SharedString = t("addons.studio.review");
        body.child(
            Button::new("selected-review")
                .small()
                .outline()
                .rounded(CAPSULE_RADIUS)
                .label(label)
                .on_click(move |_, w, cx| {
                    crate::catalog::details::extension(details.clone(), w, cx)
                }),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn all_five_packages_use_the_strict_install_path() {
        let mut ids = std::collections::HashSet::new();
        for entry in super::PICKS {
            let tmp = tempfile::tempdir().unwrap();
            let file = entry.package(tmp.path()).unwrap();
            let report = irori_extensions::validate_extension_zip(&file, true).unwrap();
            assert!(report.is_ok());
            assert_eq!(report.ext_id.as_deref(), Some(entry.id));
            assert!(ids.insert(entry.id));
        }
    }
}
