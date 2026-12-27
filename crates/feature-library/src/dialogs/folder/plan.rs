//! The plan is read-only until the user confirms the selected games.
use super::*;
use irori_engines::{EngineRef, Host, bios::SystemState, systems};
use std::collections::BTreeMap;

pub(super) struct SystemPlan {
    pub id: String,
    engine: String,
    install: Option<(EngineRef, bool)>,
    ready: bool,
    bios: Option<SystemState>,
}
pub(super) async fn inspect(
    b: &irori_services::Backend,
    roms: &[(RomEntry, Option<String>)],
) -> Vec<SystemPlan> {
    let statuses = b.engine_statuses().await;
    let bios = b.bios_statuses().await;
    let fp = irori_engines::flatpak::is_available();
    let mut ids = roms
        .iter()
        .map(|(r, _)| r.system.clone())
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    ids.into_iter()
        .map(|id| {
            let choice = b.system_engine(&id, &statuses);
            let st = choice
                .as_ref()
                .and_then(|c| statuses.iter().find(|s| s.manifest.id == c.engine));
            let ready = choice.as_ref().zip(st).is_some_and(|(c, s)| s.plays(c));
            let engine = st.map(|s| s.manifest.name.clone()).unwrap_or_default();
            let install = choice.zip(st).and_then(|(c, s)| {
                let installed = s.is_installed();
                (!ready
                    && (s.manifest.installable_on(Host::current(), fp)
                        || (installed && c.core.is_some())))
                .then_some((c, installed))
            });
            let bios = bios.iter().find(|s| s.system == id).map(|s| s.state);
            SystemPlan {
                id,
                engine,
                install,
                ready,
                bios,
            }
        })
        .collect()
}
impl AddFolderDialog {
    pub(super) fn all_roms_picked(&self) -> bool {
        self.rows
            .iter()
            .all(|r| r.known || r.picked || matches!(r.item, ScannedItem::Pc(_)))
    }
    fn counts(&self) -> BTreeMap<&str, usize> {
        let mut counts = BTreeMap::new();
        for r in self.rows.iter().filter(|r| r.picked && !r.known) {
            let id = match &r.item {
                ScannedItem::Rom(g) => g.system.as_str(),
                ScannedItem::Pc(_) => "pc",
            };
            *counts.entry(id).or_default() += 1;
        }
        counts
    }
    pub(super) fn downloads(&self) -> Vec<(EngineRef, bool)> {
        if !self.install {
            return vec![];
        }
        let counts = self.counts();
        self.plan
            .iter()
            .filter(|p| counts.contains_key(p.id.as_str()))
            .filter_map(|p| p.install.clone())
            .collect()
    }
    pub(super) fn overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let counts = self.counts();
        let mut panel = v_flex().w_full().gap_2();
        let mut can_install = false;
        let mut rows = v_flex()
            .w_full()
            .bg(c.secondary)
            .rounded(rems(0.85))
            .border_1()
            .border_color(c.hairline);
        for (id, count) in &counts {
            let p = self.plan.iter().find(|p| p.id == *id);
            let sys = systems::get(id).map_or_else(|| id.to_uppercase(), |s| s.name.clone());
            let name = p.map(|p| p.engine.as_str()).unwrap_or("");
            let issue = p
                .and_then(|p| p.bios)
                .is_some_and(|s| matches!(s, SystemState::Missing | SystemState::Unrecognized));
            can_install |= p.is_some_and(|p| p.install.is_some());
            let detail = if issue && !name.is_empty() {
                format!("{name} · {}", t("library.folder.bios_notice")).into()
            } else if issue {
                t("library.folder.bios_notice")
            } else if name.is_empty() {
                SharedString::default()
            } else if p.is_some_and(|p| p.ready) {
                t_args(
                    "library.sideload.emulator_system_ready",
                    &[("engine", name)],
                )
            } else if p.is_some_and(|p| p.install.is_some()) && !self.install {
                t_args(
                    "library.sideload.emulator_system_auto_install",
                    &[("engine", name)],
                )
            } else {
                name.to_owned().into()
            };
            rows = rows.child(
                h_flex()
                    .flex_shrink_0()
                    .gap_3()
                    .p_2()
                    .items_center()
                    .children(irori_ui::components::SystemLogo::of(
                        id,
                        rems(4.),
                        rems(1.9),
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_semibold().child(sys))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if issue { c.primary } else { c.muted })
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .pr_2()
                            .child(count.to_string()),
                    ),
            );
        }
        if !counts.is_empty() {
            panel = panel.child(
                rows.id("folder-platforms")
                    .max_h(rems(12.))
                    .overflow_y_scroll(),
            )
        }
        if can_install
            && cx
                .try_global::<irori_ui::hooks::Hooks>()
                .is_some_and(|h| h.install_for_import.is_some())
        {
            panel = panel.child(
                Checkbox::new("folder-install-engines")
                    .label(t("library.folder.install_engines"))
                    .checked(self.install)
                    .disabled(self.adding)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.install = *on;
                        cx.notify()
                    })),
            );
        }
        panel
            .child(
                h_flex().child(
                    ghost_btn(
                        "folder-details",
                        if self.expanded {
                            t("library.lutris.progress.hide_details")
                        } else {
                            t("library.lutris.progress.show_details")
                        },
                        cx.listener(|this, _, _, cx| {
                            this.expanded = !this.expanded;
                            cx.notify()
                        }),
                    )
                    .with_icon(if self.expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }),
                ),
            )
            .into_any_element()
    }
}
