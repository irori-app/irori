//! On-demand author tools. Source code runs only on an explicit offline test.
use super::*;
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    ElementId,
    component::{Disableable as _, WindowExt as _},
};
use irori_extensions::{ExtensionKind as Kind, dx};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, modal_footer, open_modal_shell,
};
use irori_ui::theme::UiColors;
use std::path::{Path, PathBuf};

mod canvas;
mod editor;
mod lab;
mod release;
mod web;
use dx::visual::{Layout, Recipe};
use lab::{Lab, Report};

/// The ordinary offline fixture runner supplies only synthetic games and
/// mock responses. It uses a separate temporary profile for the worker.
pub(crate) fn preview(path: &Path) -> Result<String> {
    let data = Lab::default().run(path)?;
    Ok(fixture_summary(&data["results"]))
}

// Only show plain, bounded sample data in the install flow. The Studio
// deliberately keeps the full developer report for authors.
fn fixture_summary(results: &serde_json::Value) -> String {
    use irori_extensions::dx::visual::GAMES;
    use serde_json::Value;
    if let Some(keys) = results
        .pointer("/collection.filter/0/game_keys")
        .and_then(Value::as_array)
    {
        let titles = keys
            .iter()
            .filter_map(|key| {
                let n = key
                    .as_str()?
                    .strip_prefix("steam:")?
                    .parse::<usize>()
                    .ok()?;
                GAMES.get(n).map(|(title, _, _)| *title)
            })
            .take(GAMES.len())
            .collect::<Vec<_>>();
        if !titles.is_empty() {
            return format!(
                "{}  ·  {}\n{}",
                t("settings.addons.workshop.preview"),
                titles.len(),
                titles.join("   ·   ")
            );
        }
    }
    for pointer in [
        "/ui.action/node/children/0/value",
        "/feed.items/0/title",
        "/ui.slot/label",
        "/ui.slot/title",
    ] {
        if let Some(label) = results
            .pointer(pointer)
            .and_then(Value::as_str)
            .filter(|label| !label.trim().is_empty())
        {
            return label
                .chars()
                .filter(|c| !c.is_control())
                .take(140)
                .collect();
        }
    }
    format!("✓  {}", t("settings.addons.workshop.test"))
}

struct Project {
    path: PathBuf,
    id: String,
    events: Vec<String>,
    visual: Option<Recipe>,
    _tmp: Option<tempfile::TempDir>,
}
impl Project {
    fn read(path: PathBuf, tmp: Option<tempfile::TempDir>) -> Result<Self> {
        let (manifest, _) = irori_extensions::load_extension_dir(&path)?;
        let visual = Recipe::reopen(&path).ok().flatten();
        let events = manifest.events.declared().map(str::to_owned).collect();
        Ok(Self {
            path,
            id: manifest.id,
            events,
            visual,
            _tmp: tmp,
        })
    }
}
struct Studio {
    parent: gpui_kit::WeakEntity<AddonsView>,
    kind: Kind,
    project: Option<Project>,
    visual: bool,
    recipe: Recipe,
    previous: Option<Recipe>,
    name: Entity<InputState>,
    _sub: Subscription,
    wires: web::Wires,
    lab: Lab,
    busy: bool,
    result: Option<Result<Report>>,
}
const TEMPLATES: [(Kind, &str, &str); 5] = [
    (
        Kind::UiSlot,
        "settings.addons.workshop.badges",
        "community.lantern",
    ),
    (
        Kind::Collection,
        "settings.addons.workshop.collections",
        "community.shelf",
    ),
    (
        Kind::Artwork,
        "addons.scene.block.library.meta_fetch.section_artwork",
        "community.art",
    ),
    (
        Kind::General,
        "settings.addons.workshop.metadata",
        "community.metadata",
    ),
    (
        Kind::StoreAdapter,
        "settings.addons.kind.store_adapter",
        "community.store",
    ),
];

pub(super) fn open_studio(
    parent: gpui_kit::WeakEntity<AddonsView>,
    pick: Option<gallery::Edition>,
    w: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| {
        let name =
            cx.new(|cx| InputState::new(w, cx).placeholder(t("settings.addons.workshop.name")));
        let sub = cx.subscribe_in(&name, w, |s: &mut Studio, field, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                s.recipe.title = field.read(cx).value().to_string();
                s.result = None;
                cx.notify();
            }
        });
        Studio {
            parent,
            kind: Kind::UiSlot,
            project: None,
            visual: pick.is_none(),
            name,
            _sub: sub,
            recipe: Recipe::studio(),
            wires: web::Wires::new(w, cx),
            previous: None,
            lab: Lab::default(),
            busy: false,
            result: None,
        }
    });
    if let Some(pick) = pick {
        view.update(cx, |s, cx| {
            s.load_project(
                move || {
                    let tmp = tempfile::tempdir()?;
                    let path = dx::projects::example_sources(
                        tmp.path(),
                        &pick.local_manifest()?,
                        pick.script,
                    )?;
                    Project::read(path, Some(tmp))
                },
                w,
                cx,
            )
        });
    }
    open_modal_shell(
        ModalShellSpec {
            title: t("settings.addons.workshop.title"),
            width_rems: 56.,
            scroll: Some(("studio-scroll".into(), 32.)),
            ..Default::default()
        },
        Rc::new(move |_, _| view.clone().into_any_element()),
        Some(Rc::new(|_, cx| {
            let close = CapsuleBtn::outline("studio-close", t("settings.addons.action.close"))
                .debug("studio-close")
                .on_press(|_, w, cx| w.close_dialog(cx));
            modal_footer(
                None,
                vec![
                    crate::help::button(crate::help::Topic::Badge),
                    close.into_any_element(),
                ],
                cx,
            )
        })),
        w,
        cx,
    );
}

impl Studio {
    fn work(
        &mut self,
        job: impl FnOnce() -> Result<Report> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.result = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.spawn_blocking(job).await? });
        irori_ui::state::complete_in(w, cx, task, |s, result, _, cx| {
            s.busy = false;
            s.result = Some(result);
            cx.notify();
        });
    }
    fn load_project(
        &mut self,
        job: impl FnOnce() -> Result<Project> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.result = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.spawn_blocking(job).await? });
        irori_ui::state::complete_in(w, cx, task, move |s, next, w, cx| {
            s.busy = false;
            match next {
                Err(err) => s.result = Some(Err(err)),
                Ok(p) => {
                    s.visual = p.visual.is_some();
                    if let Some(r) = &p.visual {
                        s.name
                            .update(cx, |v, cx| v.set_value(r.title.clone(), w, cx));
                        s.recipe = r.clone();
                        s.sync_web(w, cx);
                        s.previous = None;
                    }
                    s.lab = Lab::default();
                    s.project = Some(p);
                }
            }
            cx.notify();
        });
    }
    fn open_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = irori_ui::components::dialog_controls::pick_path(
            true,
            t("settings.addons.picker.folder_prompt"),
            cx,
        );
        irori_ui::state::complete_in(w, cx, rx, |s, path, w, cx| {
            if let Some(path) = path
                && !s.busy
            {
                s.load_project(move || Project::read(path, None), w, cx);
            }
        });
    }
    fn choose_path(&mut self, pack: bool, w: &mut Window, cx: &mut Context<Self>) {
        let kind = self.kind;
        let recipe = self.visual.then(|| self.recipe.clone());
        let name = if pack {
            "project.irori-ext.zip"
        } else if self.visual {
            "community.first"
        } else {
            TEMPLATES
                .iter()
                .find(|v| v.0 == kind)
                .map_or("community.lantern", |v| v.2)
        };
        let rx = cx.prompt_for_new_path(Path::new("."), Some(name));
        irori_ui::state::complete_in(w, cx, rx, move |s, res, w, cx| {
            let Ok(Ok(Some(path))) = res else { return };
            if s.busy {
                return;
            }
            if pack {
                if let Some(p) = s.active_project() {
                    let dir = p.path.clone();
                    let lab = s.lab.clone();
                    s.work(move || lab.pack(&dir, &path), w, cx);
                }
            } else {
                s.load_project(
                    move || {
                        if let Some(recipe) = recipe {
                            recipe.save_as(&path)?;
                        } else {
                            dx::projects::create_project(&path, kind)?;
                        }
                        Project::read(path, None)
                    },
                    w,
                    cx,
                );
            }
        });
    }
    fn active_project(&self) -> Option<&Project> {
        self.project.as_ref().filter(|p| {
            if self.visual {
                p.visual.as_ref() == Some(&self.recipe)
            } else {
                p.visual.is_none()
            }
        })
    }
    fn actions(&self, p: &Project) -> AnyElement {
        let mut row = h_flex().w_full().flex_wrap().gap_2();
        if p._tmp.is_none() {
            let parent = self.parent.clone();
            let dir = p.path.clone();
            let path = dir.clone();
            row = row
                .child(
                    CapsuleBtn::outline("session", t("settings.addons.workshop.session"))
                        .off(self.busy)
                        .on_press(move |_, w, cx| {
                            w.close_dialog(cx);
                            crate::open_dev_extension(dir.clone(), w, cx);
                        }),
                )
                .child(
                    CapsuleBtn::outline(
                        "install-project",
                        t("manage.addons.catalog.preview_review_extension"),
                    )
                    .off(self.busy)
                    .on_press(move |_, w, cx| {
                        if let Err(err) = parent
                            .update(cx, |view, cx| view.install_local_path(path.clone(), w, cx))
                        {
                            tracing::debug!("Extension manager closed: {err}");
                        }
                    }),
                );
        }
        row.into_any_element()
    }
}
impl Render for Studio {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let mut content = v_flex().w_full().gap_2();
        let mut toolbar = h_flex().gap_1().flex_wrap();
        for (i, key) in [
            "settings.addons.workshop.visual",
            "settings.addons.workshop.code",
        ]
        .into_iter()
        .enumerate()
        {
            let b = Button::new(ElementId::Name(format!("mode-{i}").into()))
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(t(key))
                .disabled(self.busy);
            let b = if self.visual == (i == 0) {
                b.primary()
            } else {
                b.ghost()
            };
            toolbar = toolbar.child(b.on_click(cx.listener(move |s, _, _, cx| {
                s.visual = i == 0;
                s.result = None;
                cx.notify();
            })));
        }
        toolbar = toolbar
            .child(
                CapsuleBtn::ghost("project-open", t("settings.addons.workshop.open"))
                    .off(self.busy)
                    .on_press(cx.listener(|s, _, w, cx| s.open_project(w, cx))),
            )
            .child(
                CapsuleBtn::ghost("project-ai-ctx", t("settings.addons.workshop.ai_context"))
                    .btn_icon(IconName::Sparkles)
                    .debug("project-ai-ctx")
                    .off(self.busy)
                    .on_press(cx.listener(|s, _, w, cx| {
                        let kind = match s.kind {
                            Kind::UiSlot => "ui-slot",
                            Kind::Collection => "collection",
                            Kind::Artwork => "artwork",
                            Kind::StoreAdapter => "store-adapter",
                            Kind::General => "general",
                        };
                        let args = [
                            "ai-context".to_owned(),
                            "--kind".to_owned(),
                            kind.to_owned(),
                        ];
                        if let Ok(out) = dx::run_ext_cli(&args)
                            && !out.stdout.is_empty()
                        {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(out.stdout));
                            irori_ui::toast::notify_success(
                                t("settings.addons.workshop.ai_context_copied"),
                                w,
                                cx,
                            );
                        }
                    })),
            );
        let save = CapsuleBtn::outline(
            "project-create",
            t(if self.visual {
                "addons.mix.save_as"
            } else {
                "settings.addons.runtime.create"
            }),
        )
        .off(self.busy || (self.visual && !self.valid_draft()))
        .on_press(cx.listener(|s, _, w, cx| s.choose_path(false, w, cx)));
        let author_actions = h_flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(save)
            .children(self.visual.then(|| {
                CapsuleBtn::outline("project-draft", t("addons.canvas.test"))
                    .off(
                        self.busy
                            || !self.valid_draft()
                            || (self.recipe.source.is_some()
                                && matches!(
                                    self.wires.example,
                                    web::Example::Missing | web::Example::Waiting
                                )),
                    )
                    .on_press(cx.listener(|s, _, w, cx| {
                        let recipe = s.recipe.clone();
                        let sample = s.wires.body(cx);
                        s.work(move || draft_report(&recipe, &sample), w, cx);
                    }))
            }));
        content = content.child(
            h_flex()
                .w_full()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(toolbar)
                .child(author_actions),
        );
        if let Some(res) = &self.result {
            content = content.child(
                div()
                    .w_full()
                    .bg(c.muted_bg)
                    .rounded_lg()
                    .p_2()
                    .child(self.inspector(res, cx)),
            );
        } else if self.busy {
            content = content.child(t("shell.addons.slot.loading"));
        }
        if self.visual {
            content = content.child(self.editor(cx));
        } else {
            let mut templates = h_flex().gap_1().flex_wrap();
            for (i, (kind, label, _)) in TEMPLATES.into_iter().enumerate() {
                let b = Button::new(ElementId::Name(format!("starter-{i}").into()))
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .label(t(label));
                let b = if kind == self.kind {
                    b.primary()
                } else {
                    b.outline()
                };
                templates = templates.child(b.disabled(self.busy).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.kind = kind;
                        cx.notify();
                    },
                )));
            }
            content = content.child(templates);
        }
        if let Some(project) = self.active_project() {
            content = content.child(
                div()
                    .min_w_0()
                    .text_sm()
                    .truncate()
                    .child(project.id.clone()),
            );
            if !self.visual && project._tmp.is_none() {
                content = content.child(
                    div()
                        .text_xs()
                        .whitespace_normal()
                        .child(t("settings.addons.workshop.edit")),
                );
            }
            content = content.child(self.test_controls(project, cx));
            if project._tmp.is_none() {
                content = content.child(self.actions(project));
            }
        }
        if let Some(res) = &self.result {
            let (text, safe) = match res {
                Ok(r) => (r.display.clone(), r.safe.clone()),
                Err(err) => (
                    format!("{err:#}"),
                    r#"{"api":1,"ok":false,"offline":true}"#.into(),
                ),
            };
            if let Ok(report) = res
                && let Some(zip) = &report.archive
                && self.project.as_ref().is_some_and(|p| p._tmp.is_none())
            {
                let archive = zip.clone();
                content = content.child(
                    CapsuleBtn::outline("review-release", t("settings.addons.workshop.review_zip"))
                        .on_press(move |_, w, cx| release::open_review(archive.clone(), w, cx)),
                );
            }
            let log = div()
                .w_full()
                .p_2()
                .bg(c.muted_bg)
                .text_color(if res.is_ok() { c.fg } else { c.danger })
                .text_sm()
                .whitespace_normal()
                .child(text.chars().take(8192).collect::<String>());
            content = content
                .child(irori_ui::style::max_h_scroll("studio-log", rems(10.), log))
                .child(
                    Button::new("share-report")
                        .small()
                        .ghost()
                        .label(t("settings.addons.workshop.copy"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(safe.clone()))
                        }),
                );
        }
        content
    }
}

/// Use the same generator and isolated test worker as saved projects.
fn draft_report(recipe: &Recipe, sample: &str) -> Result<Report> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("community.draft");
    recipe.save_as(&dir)?;
    let mut lab = Lab::default();
    let responses = recipe
        .source
        .as_ref()
        .map(|source| source.sample_file(sample))
        .transpose()?;
    if let Some(file) = &responses {
        lab = lab.with_responses(file.path().to_owned());
    }
    lab.test(&dir)
}

#[cfg(test)]
mod draft_tests {
    use super::*;
    #[test]
    #[ignore = "run alongside the packaged irori-ext-host helper"]
    fn studio_runs_unsigned_drafts_with_custom_json() {
        let mut recipe = Recipe::studio();
        recipe.title = "Demo".into();
        for layout in [
            Layout::Panel,
            Layout::Collection,
            Layout::Badge,
            Layout::Request,
            Layout::Import,
        ] {
            recipe.select(layout);
            let sample = r#"{"data":{"score":78,"title":"Cloud city"}}"#;
            let report = draft_report(&recipe, sample).unwrap();
            assert!(report.archive.is_none());
            if layout == Layout::Request {
                assert!(report.display.contains("78"));
            }
            if layout == Layout::Import {
                assert!(report.display.contains("Cloud city"));
            }
            assert!(!report.safe.contains("Cloud city"));
        }
    }
}
