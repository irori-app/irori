//! Lightweight built-in GPUI readers for plain-text/DOS manuals and scanned
//! image manual pages. All disk reads and OS opens delegate to
//! `irori_services::MetadataService` off the UI thread.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ObjectFit, ParentElement as _, Render,
    SharedString, Styled as _, StyledImage as _, Window, div, img, rems,
};
use irori_services::manuals::ManualTextContent;
use irori_ui::art::LruImageCache;
use irori_ui::backend;
use irori_ui::components::{ModalShellSpec, close_modal_button, muted_xs, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::open_externally;

/// Open the built-in monospace reader modal for a plain-text/Markdown/DOS manual.
pub(super) fn open_text_viewer(
    path: PathBuf,
    display_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| TextManualViewer::new(path, window, cx));
    open_modal_shell(
        ModalShellSpec::new(SharedString::from(display_name), 52.0),
        Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// Open the built-in image reader modal for a scanned manual page (with sibling
/// page navigation when multiple scanned pages live in the same folder).
pub(super) fn open_image_viewer(
    path: PathBuf,
    display_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| ImageManualViewer::new(path, window, cx));
    open_modal_shell(
        ModalShellSpec::new(SharedString::from(display_name), 64.0),
        Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

enum TextLoad {
    Loading,
    Ready(ManualTextContent),
    Failed(SharedString),
}

struct TextManualViewer {
    path: PathBuf,
    state: TextLoad,
}

impl TextManualViewer {
    fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let b = backend(cx);
        let read_path = path.clone();
        let task = irori_ui::run(
            cx,
            async move { b.metadata.read_manual_text(read_path).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.state = match result {
                    Ok(content) => TextLoad::Ready(content),
                    Err(e) => TextLoad::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            }) {
                tracing::debug!("text manual viewer closed before load completed: {err:#}");
            }
        })
        .detach();
        Self {
            path,
            state: TextLoad::Loading,
        }
    }
}

impl Render for TextManualViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let rem = window.rem_size();
        let vis = visible_size(window);
        let body_h = (vis.height - rem * 15.0).max(rems(14.0).to_pixels(rem));
        let mono = cx.theme().mono_font_family.clone();
        let path_ext = self.path.clone();
        let path_reveal = self.path.clone();

        let body = match &self.state {
            TextLoad::Loading => h_flex()
                .h(body_h)
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
            TextLoad::Failed(err) => v_flex()
                .gap_2()
                .py_4()
                .child(div().text_sm().text_color(colors.danger).child(err.clone()))
                .into_any_element(),
            TextLoad::Ready(content) => v_flex()
                .w_full()
                .gap_2()
                .when(content.truncated, |col| {
                    col.child(muted_xs(t("game.manuals.truncated"), cx))
                })
                .child(
                    surface_box(cx).w_full().h(body_h).overflow_hidden().child(
                        div()
                            .id("manual-text-scroll")
                            .size_full()
                            .overflow_y_scrollbar()
                            .p_4()
                            .font_family(mono)
                            .text_xs()
                            .line_height(rems(1.35))
                            .whitespace_normal()
                            .child(content.text.clone()),
                    ),
                )
                .into_any_element(),
        };

        let copy_text = match &self.state {
            TextLoad::Ready(c) if !c.text.is_empty() => Some(c.text.clone()),
            _ => None,
        };
        let left_actions = h_flex()
            .gap_1p5()
            .when_some(copy_text, |row, text| {
                row.child(
                    Button::new("manual-text-copy")
                        .ghost()
                        .small()
                        .icon(IconName::Copy)
                        .label(t("game.manuals.copy"))
                        .on_click(move |_, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            window.push_notification(
                                Notification::success(t("game.manuals.copied")),
                                cx,
                            );
                        }),
                )
            })
            .child(
                Button::new("manual-text-open-ext")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .label(t("game.manuals.open_external"))
                    .on_click(move |_, window, cx| open_externally(path_ext.clone(), window, cx)),
            )
            .child(
                Button::new("manual-text-reveal")
                    .ghost()
                    .small()
                    .icon(IconName::FolderOpen)
                    .label(t("game.extras.show"))
                    .on_click(move |_, _, cx| cx.reveal_path(&path_reveal)),
            );

        v_flex().w_full().gap_3().child(body).child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .pt_2()
                .border_t_1()
                .border_color(colors.hairline)
                .child(left_actions)
                .child(close_modal_button(
                    "manual-text-done",
                    t("game.details.done"),
                )),
        )
    }
}

struct ImageManualViewer {
    pages: Vec<PathBuf>,
    index: usize,
    focus: FocusHandle,
    image_cache: Entity<LruImageCache>,
}

impl Focusable for ImageManualViewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ImageManualViewer {
    fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let image_cache = LruImageCache::with_budget(8, 32 * 1024 * 1024, cx);
        let b = backend(cx);
        let lookup = path.clone();
        let task = irori_ui::state::run_infallible(cx, async move {
            b.metadata.manual_image_siblings(lookup).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(pages) = task.await else {
                return;
            };
            if pages.is_empty() {
                return;
            }
            if let Err(err) = this.update(cx, |this, cx| {
                let target = this.pages.get(this.index).cloned();
                let pos = target
                    .as_ref()
                    .and_then(|t| pages.iter().position(|p| p == t))
                    .unwrap_or(0);
                this.pages = pages;
                this.index = pos;
                cx.notify();
            }) {
                tracing::debug!("image manual viewer closed before siblings loaded: {err:#}");
            }
        })
        .detach();
        Self {
            pages: vec![path],
            index: 0,
            focus,
            image_cache,
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.pages.len() <= 1 {
            return;
        }
        let len = self.pages.len() as isize;
        self.index = (self.index as isize + delta).rem_euclid(len) as usize;
        cx.notify();
    }

    fn current_path(&self) -> Option<&PathBuf> {
        self.pages.get(self.index)
    }
}

impl Render for ImageManualViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let rem = window.rem_size();
        let vis = visible_size(window);
        let stage_h = (vis.height - rem * 15.0).max(rems(16.0).to_pixels(rem));
        let count = self.pages.len();
        let current = self.current_path().cloned();

        let stage = surface_box(cx)
            .w_full()
            .h(stage_h)
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .p_2()
            .when_some(current.clone(), |box_, path| {
                box_.child(
                    img(path)
                        .image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            });

        let pager = (count > 1).then(|| {
            let label = t_args(
                "game.manuals.page_counter",
                &[
                    ("current", &(self.index + 1).to_string()),
                    ("total", &count.to_string()),
                ],
            );
            h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("manual-img-prev")
                        .outline()
                        .xsmall()
                        .icon(IconName::ChevronLeft)
                        .accessibility_label(t("game.manuals.prev_page"))
                        .disabled(count <= 1)
                        .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
                )
                .child(muted_xs(label, cx))
                .child(
                    Button::new("manual-img-next")
                        .outline()
                        .xsmall()
                        .icon(IconName::ChevronRight)
                        .accessibility_label(t("game.manuals.next_page"))
                        .disabled(count <= 1)
                        .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
                )
        });

        let left_actions = h_flex().items_center().gap_1p5().children(pager).when_some(
            current.clone(),
            |row, p| {
                let reveal = p.clone();
                row.child(
                    Button::new("manual-img-open-ext")
                        .ghost()
                        .small()
                        .icon(IconName::ExternalLink)
                        .label(t("game.manuals.open_external"))
                        .on_click(move |_, window, cx| open_externally(p.clone(), window, cx)),
                )
                .child(
                    Button::new("manual-img-reveal")
                        .ghost()
                        .small()
                        .icon(IconName::FolderOpen)
                        .label(t("game.extras.show"))
                        .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                )
            },
        );

        v_flex()
            .id("manual-image-viewer")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                match ev.keystroke.key.as_str() {
                    "left" => this.step(-1, cx),
                    "right" => this.step(1, cx),
                    "home" => {
                        this.index = 0;
                        cx.notify();
                    }
                    "end" => {
                        this.index = this.pages.len().saturating_sub(1);
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .w_full()
            .gap_3()
            .child(stage)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .child(left_actions)
                    .child(close_modal_button(
                        "manual-img-done",
                        t("game.details.done"),
                    )),
            )
    }
}
