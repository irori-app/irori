//! First-party shortcuts. Use isolated local examples only before a verified catalog is available.
use super::*;
use crate::trial_bar::cached_verified_catalog;
use gpui_kit::{
    ElementId, SharedString,
    component::{Disableable as _, StyledExt as _},
};
use irori_extensions::InstalledExtensionInfo;
use irori_ui::theme::UiColors;

#[derive(Clone, Copy)]
pub(super) struct Edition {
    name: &'static str,
    id: &'static str,
    caption: &'static str,
    local_id: &'static str,
    manifest: &'static str,
    pub(super) script: &'static str,
}
macro_rules! edition {
    ($slug:literal, $name:literal,$caption:literal) => {
        Edition {
            name: $name,
            id: concat!("irori.", $slug),
            caption: $caption,
            local_id: concat!("community.example.", $slug),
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
    pub(super) fn local_manifest(self) -> anyhow::Result<String> {
        let mut doc: serde_json::Value = serde_json::from_str(self.manifest)?;
        anyhow::ensure!(doc["id"] == self.id, "unexpected example ID");
        doc["id"] = self.local_id.into();
        doc["name"] = format!("{} ({})", self.name, self.local_id).into();
        Ok(serde_json::to_string(&doc)?)
    }
    fn package(self, tmp: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
        irori_extensions::dx::projects::package_example(tmp, &self.local_manifest()?, self.script)
    }
}
fn matches(task: &str, entry: Edition, caption: &str) -> bool {
    let words = match entry.id {
        "irori.backlog" => {
            "unplayed never opened installed first play session backlog instalados instalado nunca abri joguei jogados jogado sem jogar primeira partida fila pendentes zerados"
        }
        "irori.pulse" => {
            "hours most played stats chart statistics jogados horas tempo estatísticas estatisticas gráfico grafico mais"
        }
        "irori.insights" => {
            "steam reviews requirements hardware avaliações avaliacoes requisitos críticas notas recomendações"
        }
        "irori.bridge" => {
            "import export compare progress achievements snapshots comparar conquistas progresso importar exportar"
        }
        _ => {
            "release notes news updates notícias noticias novidades atualizações atualizacoes github"
        }
    };
    let index = format!("{} {} {caption} {words}", entry.name, entry.id).to_lowercase();
    let mut meaningful = false;
    for word in task
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        if matches!(
            word,
            "os" | "as"
                | "de"
                | "dos"
                | "da"
                | "que"
                | "eu"
                | "para"
                | "meus"
                | "jogos"
                | "jogo"
                | "the"
                | "my"
                | "games"
                | "game"
                | "i"
                | "have"
                | "ve"
                | "to"
                | "an"
                | "a"
                | "and"
                | "e"
                | "com"
                | "ainda"
                | "não"
                | "nao"
                | "em"
                | "ver"
                | "find"
                | "show"
                | "me"
                | "played"
        ) {
            continue;
        }
        meaningful = true;
        if !index.contains(word) {
            return false;
        }
    }
    meaningful || index.contains(task)
}

pub(crate) fn matches_task(id: &str, query: &str, caption: &str) -> bool {
    PICKS
        .iter()
        .any(|p| p.id == id && matches(query, *p, caption))
}

pub(super) fn matching(query: &str, snapshot: &AddonsSnapshot, cx: &App) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let catalog = cached_verified_catalog(cx);
    PICKS
        .iter()
        .enumerate()
        .filter_map(|(i, pick)| {
            let visible = catalog.is_none()
                || snapshot.find_extension(pick.id).is_some()
                || catalog
                    .as_ref()
                    .and_then(|v| v.payload.find_pack(pick.id))
                    .is_some_and(|e| e.kind == irori_packs::AddonKind::Extension);
            (visible && (q.is_empty() || matches(&q, *pick, &t(pick.caption)))).then_some(i)
        })
        .collect()
}

fn open_page(id: &str, w: &mut Window, cx: &mut App) {
    use irori_ui::components::{ModalShellSpec, open_modal_shell};
    if let Some(page) = crate::slot_host::sidebar_pages(cx)
        .into_iter()
        .find(|p| p.ext_id == id)
    {
        let body = (page.render_page)(w, cx);
        open_modal_shell(
            ModalShellSpec {
                title: page.title,
                width_rems: 42.,
                ..Default::default()
            },
            Rc::new(move |_, _| {
                div()
                    .w_full()
                    .h(rems(21.))
                    .child(body.clone())
                    .into_any_element()
            }),
            None,
            w,
            cx,
        );
    }
}
impl AddonsView {
    fn review_pick(&self, pick: Edition, w: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot.suppressed
            || cached_verified_catalog(cx).is_some()
            || self.snapshot.find_extension(pick.local_id).is_some()
            || self.snapshot.find_extension(pick.id).is_some()
        {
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
    pub(super) fn gallery(
        &self,
        wide: bool,
        searching: bool,
        picks: &[usize],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let first = self.snapshot.extensions.is_empty() || self.tab == AddonsTab::Extensions;
        let Some(&initial) = picks.first() else {
            return div().into_any_element();
        };
        let hidden = !searching
            && (self.featured == Some(PICKS.len()) || (!first && self.featured.is_none()));
        let current = if hidden {
            PICKS.len()
        } else {
            self.featured
                .filter(|i| picks.contains(i))
                .unwrap_or(initial)
        };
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
                        initial
                    });
                    cx.notify();
                })),
        );
        let Some(pick) = PICKS.get(current).copied() else {
            return line.into_any_element();
        };
        for &i in picks {
            let Some(entry) = PICKS.get(i).copied() else {
                continue;
            };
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
        let catalog = cached_verified_catalog(cx);
        let local = catalog.is_none() && self.snapshot.find_extension(pick.id).is_none();
        let id = if local { pick.local_id } else { pick.id };
        let installed = self.snapshot.find_extension(id);
        let entry = catalog
            .as_ref()
            .and_then(|v| v.payload.find_pack(pick.id))
            .filter(|e| e.kind == irori_packs::AddonKind::Extension);
        let updating = installed
            .zip(entry)
            .is_some_and(|(local, e)| crate::model::is_update(&local.manifest.version, &e.version));
        let mut title = v_flex()
            .min_w_0()
            .gap_1()
            .child(div().font_semibold().text_color(c.primary).child(pick.name))
            .child(div().text_sm().whitespace_normal().child(t(pick.caption)));
        let summary = match entry {
            None if local => {
                let mut info = vec![pick.local_id.to_string()];
                if let Ok(m) =
                    serde_json::from_str::<irori_extensions::ExtensionManifest>(pick.manifest)
                {
                    info.push(format!("{} · API {}", m.version, m.api_version));
                    info.extend(crate::catalog::details::permission_lines(
                        &m.permissions,
                        &m.permissions.hosts,
                    ));
                }
                info.join(" · ")
            }
            Some(e) => format!(
                "{} · {} · {} B",
                e.author,
                e.version,
                irori_ui::i18n::format_int(e.size_bytes)
            ),
            None => installed
                .map(|e| e.manifest.version.clone())
                .unwrap_or_default(),
        };
        title = title.child(
            div()
                .text_xs()
                .whitespace_normal()
                .text_color(c.muted)
                .child(summary),
        );
        let can_open = installed.is_some()
            && !updating
            && crate::slot_host::sidebar_pages(cx)
                .iter()
                .any(|p| p.ext_id == id);
        title = title.flex_1().min_w(rems(11.));
        let installed = installed.is_some();
        let action = Button::new("pick-install")
            .small()
            .outline()
            .rounded(CAPSULE_RADIUS)
            .label(t(if can_open {
                "ui.notify.action_open"
            } else if updating {
                "settings.addons.action.review_upgrade"
            } else if installed {
                "addons.label.installed_mods"
            } else {
                "manage.addons.catalog.preview_review_extension"
            }))
            .disabled(installed && !updating && !can_open)
            .on_click(cx.listener(move |this, _, w, cx| {
                if can_open {
                    open_page(id, w, cx)
                } else if local {
                    this.review_pick(pick, w, cx)
                } else {
                    crate::catalog::open_addon_preview(pick.id.to_owned(), w, cx);
                }
            }));
        let mut actions = h_flex().gap_1().flex_wrap();
        if local {
            actions = actions.child(
                Button::new("pick-test")
                    .small()
                    .ghost()
                    .label(t("settings.addons.workshop.test"))
                    .on_click(cx.listener(move |_, _, w, cx| {
                        workshop::open_studio(cx.weak_entity(), Some(pick), w, cx)
                    })),
            );
        } else if let Some(item) = entry.filter(|_| !installed || updating).cloned()
            && let Some(catalog) = catalog
        {
            actions = actions.child(
                Button::new("pick-test")
                    .small()
                    .ghost()
                    .label(t("manage.addons.catalog.test_download"))
                    .on_click(move |_, w, cx| {
                        crate::trial_bar::extension::preview(
                            catalog.clone(),
                            item.clone(),
                            None,
                            w,
                            cx,
                        )
                    }),
            );
        }
        let actions = actions.child(action);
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
            .child(content.child(title).child(actions))
            .into_any_element()
    }
    pub(super) fn details(
        &self,
        ext: &InstalledExtensionInfo,
        wide: bool,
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
        if !wide {
            body = body.w_full();
        }
        if !m.commands.is_empty() {
            body = body.child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(t("settings.addons.workshop.shortcuts")),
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
                    body = body.child(crate::slot_host::desk_keys::buttons(
                        cmd,
                        ext.grant.as_ref(),
                        cx,
                    ));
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
        let label: SharedString = t("settings.addons.workshop.review");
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
            assert!(report.is_ok(), "{report:?}");
            assert_eq!(report.ext_id.as_deref(), Some(entry.local_id));
            assert_ne!(entry.local_id, entry.id);
            assert!(ids.insert(entry.local_id));
        }
    }
    #[test]
    fn task_search_works_without_knowing_the_name() {
        for q in [
            "jogos instalados que nunca abri",
            "installed games i have never played",
            "unplayed",
            "primeira partida",
        ] {
            let hits: Vec<_> = super::PICKS
                .iter()
                .filter(|p| super::matches(q, **p, ""))
                .map(|p| p.id)
                .collect();
            assert_eq!(hits, vec!["irori.backlog"]);
        }
    }
    #[test]
    fn task_tags_are_limited_to_registered_ids() {
        assert!(super::matches_task(
            "irori.backlog",
            "jogos que nunca joguei",
            ""
        ));
        assert!(!super::matches_task(
            "example.shelf",
            "jogos que nunca joguei",
            ""
        ));
    }
}
