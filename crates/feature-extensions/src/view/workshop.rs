//! On-demand author tools. Source code runs only on an explicit offline test.
use super::*;
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    ElementId, PathPromptOptions,
    component::{Disableable as _, WindowExt as _},
};
use irori_extensions::{ExtensionKind as Kind, dx};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, modal_footer, open_modal_shell,
};
use irori_ui::theme::UiColors;
use std::path::{Path, PathBuf};

mod editor;
mod lab;
mod release;
use dx::visual::{Layout, Recipe};
use lab::{Lab, Report};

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
    lab: Lab,
    busy: bool,
    result: Option<Result<Report>>,
}
const TEMPLATES: [(Kind, &str, &str); 5] = [
    (
        Kind::UiSlot,
        "addons.scene.block.library.year.badges.eyebrow",
        "community.lantern",
    ),
    (
        Kind::Collection,
        "addons.label.collections",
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
        let name = cx.new(|cx| {
            InputState::new(w, cx).placeholder(t("addons.scene.block.library.edit.field.title"))
        });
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
            recipe: Recipe::default(),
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
                    let path =
                        dx::projects::example_sources(tmp.path(), pick.manifest, pick.script)?;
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
            width_rems: 45.,
            scroll: Some(("studio-scroll".into(), 32.)),
            ..Default::default()
        },
        Rc::new(move |_, _| view.clone().into_any_element()),
        Some(Rc::new(|_, cx| {
            let close = CapsuleBtn::outline("studio-close", t("settings.addons.action.close"))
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
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update(cx, move |s, cx| {
                s.busy = false;
                s.result = Some(result);
                cx.notify();
            }) {
                tracing::debug!("extension studio closed: {e:#}");
            }
        })
        .detach();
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
        cx.spawn_in(w, async move |this, cx| {
            let next = task.await;
            if let Err(e) = this.update_in(cx, move |s, w, cx| {
                s.busy = false;
                match next {
                    Err(err) => s.result = Some(Err(err)),
                    Ok(p) => {
                        s.visual = p.visual.is_some();
                        if let Some(r) = &p.visual {
                            s.name
                                .update(cx, |v, cx| v.set_value(r.title.clone(), w, cx));
                            s.recipe = r.clone();
                            s.previous = None;
                        }
                        s.lab = Lab::default();
                        s.project = Some(p);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("Project window closed: {e:#}");
            }
        })
        .detach();
    }
    fn open_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.addons.picker.folder_prompt")),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
                && let Err(e) = this.update_in(cx, move |s, w, cx| {
                    if !s.busy {
                        s.load_project(move || Project::read(path, None), w, cx);
                    }
                })
            {
                tracing::debug!("Project window closed: {e:#}");
            }
        })
        .detach();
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
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            if let Err(e) = this.update_in(cx, move |s, w, cx| {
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
            }) {
                tracing::debug!("Studio closed: {e:#}");
            }
        })
        .detach();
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
        toolbar = toolbar.child(
            CapsuleBtn::ghost("project-open", t("settings.addons.workshop.open"))
                .off(self.busy)
                .on_press(cx.listener(|s, _, w, cx| s.open_project(w, cx))),
        );
        content = content.child(toolbar);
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
        let save = CapsuleBtn::outline(
            "project-create",
            t(if self.visual {
                "addons.mix.save_as"
            } else {
                "settings.addons.runtime.create"
            }),
        )
        .off(self.busy || (self.visual && self.recipe.title.trim().is_empty()))
        .on_press(cx.listener(|s, _, w, cx| s.choose_path(false, w, cx)));
        content = content.child(
            h_flex().gap_2().child(save).children(
                self.active_project()
                    .map(|p| div().min_w_0().text_sm().truncate().child(p.id.clone())),
            ),
        );
        if let Some(project) = self.active_project() {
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
        if self.busy {
            content = content.child(t("shell.addons.slot.loading"));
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
                    CapsuleBtn::outline("review-release", t("addons.share.review"))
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
