//! Share a visual snapshot. The chooser is intentionally separate from the
//! installed pack editor and from extension approval.
pub mod compare;
mod recent;
mod render;
mod studio;
use irori_packs::share::Screen;
use irori_packs::share::studio::{Design, Session, Snapshot};
mod tasks;

use crate::host::{
    backend,
    components::{CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, modal_footer, open_modal_shell},
    i18n::t,
    pack_theme,
    theme::hsla_to_hex6,
    toast::{notify_error, notify_success},
};
use anyhow::Result;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, Image, IntoElement,
    ParentElement as _, PathPromptOptions, Render, RenderImage, SharedString, Styled as _, Window,
    component::{
        ActiveTheme as _, WindowExt as _, h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div, rems,
};
use irori_packs::{
    ThemeModePref, ThemeSeed,
    share::{Attachment, Desktop, Draft, Export, Media, Review, Scope},
    typeface::Status,
};
use std::{path::Path, rc::Rc, sync::Arc};

pub fn button() -> AnyElement {
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_2()
        .child(
            CapsuleBtn::outline("share-open", t("addons.share.title"))
                .debug("share-open")
                .on_press(|_, w, cx| start(false, w, cx)),
        )
        .child(
            CapsuleBtn::outline("studio-open", "Theme Studio".into())
                .debug("studio-open")
                .on_press(|_, w, cx| start(true, w, cx)),
        )
        .into_any_element()
}

fn desktop(cx: &App) -> Desktop {
    let settings = backend(cx).settings.app();
    let ui = &settings.ui;
    let layout = pack_theme::active_layout(ui, cx);
    let (radius, lift) = pack_theme::cover_geometry(ui, cx);
    let c = cx.theme();
    let hex = |v| format!("#{}", hsla_to_hex6(v));
    let seed = ThemeSeed {
        mode: if c.is_dark() {
            ThemeModePref::Dark
        } else {
            ThemeModePref::Light
        },
        background: hex(c.background),
        surface: hex(c.secondary),
        foreground: hex(c.foreground),
        accent: hex(c.primary),
        highlight: None,
    };
    let mut d = Desktop::new(seed);
    if pack_theme::fonts::family(ui, false, cx).is_some()
        && let Some(Status::Builtin(choice)) = pack_theme::fonts::status(cx, false)
    {
        d.font = choice.clone();
    }
    d.game_page = layout.game_page;
    d.overlay = layout.overlay;
    d.transitions = layout.transitions;
    d.typography = layout.typography.unwrap_or(1.);
    d.border = layout.surfaces.border.unwrap_or(1.);
    d.opacity = layout.surfaces.opacity.unwrap_or(0.9);
    d.sidebar = match layout.sidebar_rem {
        Some(w) if w < 13. => "compact",
        Some(w) if w > 15. => "wide",
        _ => "standard",
    }
    .into();
    d.density = pack_theme::card_density(ui, cx);
    d.radius = f32::from(radius).clamp(0., 24.);
    d.lift = lift.clamp(0., 12.);
    d
}

/// Open the same editor from a desktop shortcut or the appearance panel.
pub fn open_theme_studio(w: &mut Window, cx: &mut App) {
    open_studio(false, w, cx)
}

pub fn open_theme_gallery(w: &mut Window, cx: &mut App) {
    open_studio(true, w, cx)
}

fn open_studio(gallery: bool, w: &mut Window, cx: &mut App) {
    if !w.has_active_dialog(cx)
        && !backend(cx).boot_guard.is_suppressed()
        && !crate::host::models::viewer_mode(cx)
    {
        start_at(true, gallery, w, cx);
    }
}

fn desktop_snapshot(prefs: &crate::host::settings::UiPrefs, cx: &App) -> Snapshot<Desktop> {
    let visual = desktop(cx);
    match pack_theme::media::visual_manifest(prefs, cx) {
        Some(pack) => Snapshot::desktop(visual, pack, &prefs.scenes),
        None => Snapshot::builtin(visual),
    }
}

fn start(studio: bool, w: &mut Window, cx: &mut App) {
    start_at(studio, false, w, cx)
}

fn start_at(studio: bool, gallery: bool, w: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let d = desktop_snapshot(&b.settings.app().ui, cx);
    w.spawn(cx, async move |cx| {
        let result = b
            .spawn_blocking(move || {
                Design::current(d, None)
                    .map(|design| (design, if studio { recent::load() } else { Vec::new() }))
            })
            .await
            .map_err(anyhow::Error::from)
            .and_then(|v| v);
        if let Err(e) = cx.update(|w, cx| {
            if w.has_active_dialog(cx) {
                return;
            }
            match result {
                Ok(((design, fallback), recent)) => {
                    let view = open_design(design, fallback, studio, w, cx);
                    if studio {
                        w.defer(cx, move |w, cx| {
                            view.update(cx, |ed, cx| {
                                ed.recent = recent;
                                ed.welcome(w, cx);
                                if gallery {
                                    ed.toggle_market(w, cx);
                                }
                            })
                        });
                    }
                }
                Err(err) => notify_error(t("addons.share.wrong"), &err, w, cx),
            }
        }) {
            tracing::debug!("share window closed: {e:#}");
        }
    })
    .detach();
}

struct Ready {
    review: Review,
    file: Export,
    image: Arc<RenderImage>,
    passed: bool,
}

pub struct Sheet {
    recent: Vec<recent::Project>,
    saved: Option<(Design, String)>,
    widgets: Option<gpui_kit::AnyView>,
    desk: Option<Box<studio::workbench::compose::Desk>>,
    restore_screen: bool,
    comparing: Option<[crate::host::settings::SceneChoices; 2]>,
    session: Session,
    studio: Option<studio::State>,
    fallback: Option<Scope>,
    name: Entity<InputState>,
    credit: Entity<InputState>,
    license: Entity<InputState>,
    adding: Option<Media>,
    rights: bool,
    ready: Option<Ready>,
    busy: bool,
}

#[cfg(test)]
fn open(
    d: Desktop,
    screen: Option<Screen>,
    studio: bool,
    w: &mut Window,
    cx: &mut App,
) -> Entity<Sheet> {
    let has_screen = screen.is_some();
    let draft = Draft {
        name: "".into(),
        scope: if has_screen {
            Scope::Both
        } else {
            Scope::Desktop
        },
        screen: screen.unwrap_or_else(|| Screen::new(d.seed.clone())),
        desktop: d,
    };
    open_design(Design::new(draft), None, studio, w, cx)
}

/// Imported multi-target files are opened as new desktop copies. Draft
/// saves are exclusive, so the original project remains available intact.
fn desktop_project(mut design: Design) -> Design {
    design.draft.scope = Scope::Desktop;
    design.draft.screen = Screen::new(design.draft.desktop.seed.clone());
    design
        .scenes_mut()
        .retain(|id, _| id.starts_with("desktop."));
    design.controls.retain(|target, _| {
        !matches!(
            target,
            irori_addon_options::Target::Home | irori_addon_options::Target::GameAccent
        )
    });
    design.files.retain(|f| eligible(Scope::Desktop, f.kind()));
    design
}

fn sheet(
    design: Design,
    fallback: Option<Scope>,
    studio: bool,
    w: &mut Window,
    cx: &mut App,
) -> Entity<Sheet> {
    let design = desktop_project(design);
    let name =
        cx.new(|cx| InputState::new(w, cx).placeholder(t("manage.addons.catalog.sort_name")));
    let credit = cx.new(|cx| InputState::new(w, cx).placeholder(t("addons.share.credits")));
    let license = cx.new(|cx| InputState::new(w, cx).placeholder("CC0-1.0"));
    cx.new(|cx| {
        if studio {
            studio::art::open(cx);
        }
        cx.on_release_in(w, |sheet: &mut Sheet, w, _| {
            if sheet.restore_screen && w.is_fullscreen() {
                w.toggle_fullscreen();
            }
        })
        .detach();
        cx.on_release(|sheet: &mut Sheet, cx| {
            sheet.clear_ready(cx);
            if let Some(state) = &mut sheet.studio {
                release_images(state.images.take(), cx);
                studio::art::close(cx);
            }
        })
        .detach();
        Sheet {
            recent: Vec::new(),
            saved: None,
            widgets: None,
            desk: None,
            restore_screen: false,
            comparing: None,
            studio: studio.then(|| studio::State::new(&design, w, cx)),
            session: Session::new(design),
            fallback,
            name,
            credit,
            license,
            adding: None,
            rights: false,
            ready: None,
            busy: false,
        }
    })
}

fn open_design(
    design: Design,
    fallback: Option<Scope>,
    studio: bool,
    w: &mut Window,
    cx: &mut App,
) -> Entity<Sheet> {
    let view = sheet(design, fallback, studio, w, cx);
    let focus = view.read(cx).name.focus_handle(cx);
    let body = view.clone();
    let actions = view.clone();
    if studio {
        crate::host::native::dialog(w, cx, move |dialog, window, cx| {
            let visual = actions.read(cx).desk.is_some() && actions.read(cx).widgets.is_none();
            let width = if visual || window.is_fullscreen() {
                crate::host::style::visible_size(window).width
            } else {
                crate::host::components::clamped_modal_width(studio::WIDTH, window)
            };
            dialog
                .title(Sheet::toolbar(&actions, window, cx))
                .close_button(actions.read(cx).widgets.is_none())
                .keyboard(actions.read(cx).widgets.is_none())
                .overlay_closable(!visual && actions.read(cx).widgets.is_none())
                .w(width)
                .child(div().w_full().min_w_0().child(body.clone()))
                .footer(Sheet::footer(&actions, window, cx))
        });
    } else {
        open_modal_shell(
            ModalShellSpec {
                title: t("addons.share.title"),
                width_rems: 36.,
                scroll: Some(("share-scroll".into(), 28.)),
                ..Default::default()
            },
            Rc::new(move |_, _| body.clone().into_any_element()),
            Some(Rc::new(move |window, cx| {
                Sheet::footer(&actions, window, cx)
            })),
            w,
            cx,
        );
    }
    w.defer(cx, move |w, cx| focus.focus(w, cx));
    view
}

fn eligible(scope: Scope, kind: Media) -> bool {
    match kind {
        Media::PlayIcon => scope.desktop(),
        Media::AcceptGlyph | Media::MoveCue => scope.screen(),
        _ => true,
    }
}

impl Sheet {
    fn included(&self) -> Vec<Attachment> {
        self.session
            .current()
            .files
            .iter()
            .filter(|f| eligible(self.session.current().draft.scope, f.kind()))
            .cloned()
            .collect()
    }

    fn clear_ready(&mut self, cx: &mut App) {
        if let Some(ready) = self.ready.take() {
            release_images(Some([ready.image]), cx);
        }
    }

    fn edit(&mut self, cx: &mut Context<Self>) {
        self.adding = None;
        self.rights = false;
        self.clear_ready(cx);
        cx.notify();
    }

    fn build(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let mut design = self.session.current().clone();
        design.draft.name = self.name.read(cx).value().to_string();
        let renderer = cx.svg_renderer();
        match design.review() {
            Ok(review) => self.work(
                w,
                cx,
                move || {
                    let (file, png) = review.build_with_preview()?;
                    let image = Image::from_bytes(gpui_kit::ImageFormat::Png, png)
                        .to_image_data(renderer)?;
                    Ok(Ready {
                        review,
                        file,
                        image,
                        passed: false,
                    })
                },
                |this, ready, _, cx| {
                    this.clear_ready(cx);
                    this.ready = Some(ready);
                },
            ),
            Err(e) => {
                if let Some(issue) = e.downcast_ref::<irori_packs::public_text::Finding>() {
                    if !self.review_finding(issue, w, cx) {
                        notify_error(t("addons.share.private_text"), &e, w, cx)
                    }
                } else {
                    notify_error(t("addons.share.wrong"), &e, w, cx)
                }
            }
        }
    }

    fn check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.ready.as_ref().map(|r| r.file.clone()) else {
            return;
        };
        self.work(
            w,
            cx,
            move || file.test_locally(),
            |this, (), _, _| {
                if let Some(r) = &mut this.ready {
                    r.passed = true;
                }
            },
        );
    }
}

#[cfg(test)]
mod tests;

/// The Addons owner provides the private profile mixer. Studio never writes preferences.
#[derive(Clone, Copy)]
pub struct StudioMixer(pub fn(Option<StudioCopy>, &mut Window, &mut App));
pub struct StudioCopy {
    pub id: String,
    pub screen: Option<&'static str>,
    pub layout: bool,
    pub motion: bool,
}
impl gpui_kit::Global for StudioMixer {}

/// The shell coalesces this with pending art sweeps after the dialog's last frame.
pub struct StudioReclaim(pub fn(&mut App));
impl gpui_kit::Global for StudioReclaim {}

// Generated previews have private render IDs. Never evict the desktop's shared
// covers or banners. Wait until borrowed windows are back in the app.
fn release_images<const N: usize>(images: Option<[Arc<RenderImage>; N]>, cx: &mut App) {
    if let Some(images) = images {
        cx.defer(move |cx| {
            for image in images {
                cx.drop_image(image, None);
            }
        });
    }
}
