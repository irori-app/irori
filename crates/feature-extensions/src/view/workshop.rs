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

struct Studio {
    kind: Kind,
    project: Option<PathBuf>,
    busy: bool,
    result: Option<Result<String>>,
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
pub(super) fn open_studio(w: &mut Window, cx: &mut App) {
    let view = cx.new(|_| Studio {
        kind: Kind::UiSlot,
        project: None,
        busy: false,
        result: None,
    });
    open_modal_shell(
        ModalShellSpec {
            title: t("settings.addons.workshop.title"),
            width_rems: 42.,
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

fn trusted_test(path: &Path) -> Result<String> {
    let result = dx::run_ext_cli(&[
        "test".into(),
        path.to_str().context("select a UTF-8 project path")?.into(),
    ])?;
    ensure!(result.exit_code == 0, "{}", result.stderr);
    Ok(result.stdout)
}

fn tested_copy(dir: &Path, out: &Path) -> Result<String> {
    ensure!(
        out.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("zip")),
        "choose a .zip file"
    );
    let parent = out
        .parent()
        .context("select a destination")?
        .canonicalize()?;
    ensure!(
        !parent.starts_with(dir.canonicalize()?),
        "save outside the project folder"
    );
    let temp = tempfile::Builder::new()
        .suffix(".zip")
        .tempfile_in(&parent)?;
    let result = dx::handle_ext_build_to(dir, Some(temp.path()))?;
    ensure!(result.exit_code == 0, "{}", result.stderr);
    let test = trusted_test(temp.path())?;
    temp.persist_noclobber(out)
        .context("choose a new ZIP name")?;
    Ok(format!("{}\n{test}", out.display()))
}

impl Studio {
    fn work(
        &mut self,
        job: impl FnOnce() -> Result<String> + Send + 'static,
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
                && let Err(e) = this.update(cx, move |s, cx| {
                    if !s.busy {
                        s.project = Some(path);
                        s.result = None;
                        cx.notify();
                    }
                })
            {
                tracing::debug!("extension studio closed: {e:#}");
            }
        })
        .detach();
    }
    fn choose_project_path(&mut self, pack: bool, w: &mut Window, cx: &mut Context<Self>) {
        let kind = self.kind;
        let project = self.project.clone();
        let name = if pack {
            "project.irori-ext.zip"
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
                    if let Some(dir) = project {
                        s.work(move || tested_copy(&dir, &path), w, cx);
                    }
                } else {
                    s.project = None;
                    s.busy = true;
                    s.result = None;
                    cx.notify();
                    let b = backend(cx);
                    let task = irori_ui::run(cx, async move {
                        b.spawn_blocking(move || {
                            dx::projects::create_project(&path, kind)?;
                            Ok(path)
                        })
                        .await?
                    });
                    cx.spawn_in(w, async move |this, cx| {
                        let value: Result<PathBuf> = task.await;
                        if let Err(e) = this.update(cx, move |s, cx| {
                            s.busy = false;
                            match value {
                                Ok(p) => s.project = Some(p),
                                Err(err) => s.result = Some(Err(err)),
                            }
                            cx.notify();
                        }) {
                            tracing::debug!("project window closed: {e:#}");
                        }
                    })
                    .detach();
                }
            }) {
                tracing::debug!("extension studio closed: {e:#}");
            }
        })
        .detach();
    }
}
impl Render for Studio {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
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
        let mut content = v_flex().gap_3().w_full().child(templates).child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    CapsuleBtn::outline("project-create", t("settings.addons.runtime.create"))
                        .off(self.busy)
                        .on_press(cx.listener(|s, _, w, cx| s.choose_project_path(false, w, cx))),
                )
                .child(
                    CapsuleBtn::ghost("project-open", t("settings.addons.workshop.open"))
                        .off(self.busy)
                        .on_press(cx.listener(|s, _, w, cx| s.open_project(w, cx))),
                ),
        );
        if let Some(p) = self.project.clone() {
            content = content
                .child(div().text_sm().truncate().child(p.display().to_string()))
                .child(
                    div()
                        .text_sm()
                        .whitespace_normal()
                        .child(t("settings.addons.workshop.edit")),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            CapsuleBtn::primary("project-test", t("settings.addons.workshop.test"))
                                .off(self.busy)
                                .on_press(cx.listener(move |s, _, w, cx| {
                                    let dir = p.clone();
                                    s.work(move || trusted_test(&dir), w, cx);
                                })),
                        )
                        .child(
                            CapsuleBtn::outline("project-zip", t("settings.addons.workshop.zip"))
                                .off(self.busy)
                                .on_press(
                                    cx.listener(|s, _, w, cx| s.choose_project_path(true, w, cx)),
                                ),
                        ),
                );
        }
        if self.busy {
            content = content.child(t("shell.addons.slot.loading"));
        }
        if let Some(res) = &self.result {
            let text = match res {
                Ok(text) => text.clone(),
                Err(err) => format!("{err:#}"),
            };
            content = content.child(
                div()
                    .id("studio-log")
                    .max_h(rems(9.))
                    .overflow_y_scrollbar()
                    .p_2()
                    .bg(c.muted_bg)
                    .text_color(if res.is_ok() { c.fg } else { c.danger })
                    .text_sm()
                    .whitespace_normal()
                    .child(text.chars().take(1600).collect::<String>()),
            );
        }
        content
    }
}
