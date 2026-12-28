//! Share a visual snapshot. The chooser is intentionally separate from the
//! installed pack editor and from extension approval.
mod render;
mod studio;
use irori_packs::share::studio::{Design, Session};
mod tasks;

use anyhow::Result;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, Image, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Window,
    component::{
        ActiveTheme as _, WindowExt as _, h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div, rems,
};
use irori_packs::{
    ThemeModePref, ThemeSeed,
    share::{Attachment, Desktop, Draft, Export, Media, Review, Scope, Screen},
    typeface::Status,
};
use irori_ui::{
    backend,
    components::{CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, modal_footer, open_modal_shell},
    i18n::t,
    pack_theme::{self, ScreenSnapshot},
    theme::hsla_to_hex6,
    toast::{notify_error, notify_success},
};
use std::{path::Path, rc::Rc, sync::Arc};

pub(super) fn button() -> AnyElement {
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

fn start(studio: bool, w: &mut Window, cx: &mut App) {
    let d = desktop(cx);
    let Some(source) = cx.try_global::<ScreenSnapshot>() else {
        open(d, None, studio, w, cx);
        return;
    };
    let task = (source.0)(cx);
    w.spawn(cx, async move |cx| {
        let result = task.await;
        if let Err(e) = cx.update(|w, cx| {
            if w.has_active_dialog(cx) {
                return;
            }
            let screen = match result {
                Ok(screen) => Some(screen),
                Err(err) => {
                    notify_error(t("settings.addons.packs.apply_failed"), &err, w, cx);
                    None
                }
            };
            open(d, screen, studio, w, cx);
        }) {
            tracing::debug!("share window closed: {e:#}");
        }
    })
    .detach();
}

struct Ready {
    review: Review,
    file: Export,
    image: Arc<Image>,
    passed: bool,
}

struct Sheet {
    session: Session,
    studio: Option<studio::State>,
    has_screen: bool,
    name: Entity<InputState>,
    credit: Entity<InputState>,
    license: Entity<InputState>,
    adding: Option<Media>,
    rights: bool,
    ready: Option<Ready>,
    busy: bool,
}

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
    let name =
        cx.new(|cx| InputState::new(w, cx).placeholder(t("manage.addons.catalog.sort_name")));
    let credit = cx.new(|cx| InputState::new(w, cx).placeholder(t("addons.share.credits")));
    let license = cx.new(|cx| InputState::new(w, cx).placeholder("CC0-1.0"));
    let focus = name.focus_handle(cx);
    let design = Design::new(draft);
    let view = cx.new(|cx| Sheet {
        studio: studio.then(|| studio::State::new(&design, cx)),
        session: Session::new(design),
        has_screen,
        name,
        credit,
        license,
        adding: None,
        rights: false,
        ready: None,
        busy: false,
    });
    let body = view.clone();
    let actions = view.clone();
    open_modal_shell(
        ModalShellSpec {
            title: if studio {
                "Theme Studio".into()
            } else {
                t("addons.share.title")
            },
            width_rems: if studio { 46. } else { 36. },
            scroll: Some(("share-scroll".into(), 28.)),
            ..Default::default()
        },
        Rc::new(move |_, _| body.clone().into_any_element()),
        Some(Rc::new(move |_, cx| Sheet::footer(&actions, cx))),
        w,
        cx,
    );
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

    fn edit(&mut self, cx: &mut Context<Self>) {
        self.adding = None;
        self.rights = false;
        self.ready = None;
        cx.notify();
    }

    fn build(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let mut design = self.session.current().clone();
        design.draft.name = self.name.read(cx).value().to_string();
        match design.review() {
            Ok(review) => self.work(
                w,
                cx,
                move || {
                    let (file, png) = review.build_with_preview()?;
                    let image = Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, png));
                    Ok(Ready {
                        review,
                        file,
                        image,
                        passed: false,
                    })
                },
                |this, ready, _, _| this.ready = Some(ready),
            ),
            Err(e) => notify_error(t("addons.share.wrong"), &e, w, cx),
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
