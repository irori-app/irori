//! Follow the published tutorial through controls, never by editing a Scene.
use super::*;
use crate::appearance::tests::{click, settle};
use crate::host::gamepad;

struct Player<'a> {
    v: &'a mut VisualTestContext,
    view: Entity<Sheet>,
}

impl Player<'_> {
    fn press(&mut self, key: impl gpui_kit::Action + 'static) {
        self.v.update(|w, cx| w.dispatch_action(Box::new(key), cx));
        self.v.run_until_parked();
    }

    fn read<T>(&mut self, f: impl FnOnce(&Workspace) -> T) -> T {
        self.v
            .update(|_, cx| f(&self.view.read(cx).studio.as_ref().unwrap().work))
    }

    #[track_caller]
    fn choose(&mut self, name: &str, filter: impl Fn(&Action) -> bool) {
        let dest = self
            .read(|ws| {
                assert!(ws.form.is_none());
                ws.rows.iter().enumerate().find_map(|(r, row)| {
                    row.iter()
                        .position(|b| b.error.is_none() && filter(&b.action))
                        .map(|c| (r, c))
                })
            })
            .unwrap_or_else(|| panic!("missing control for {name}"));
        let cursor = |player: &mut Player<'_>| player.read(|ws| ws.cursor.unwrap_or((0, 0)));
        let now = cursor(self);
        for _ in dest.0..now.0 {
            self.press(gamepad::Up);
        }
        for _ in now.0..dest.0 {
            self.press(gamepad::Down);
        }
        let now = cursor(self);
        for _ in dest.1..now.1 {
            self.press(gamepad::Left);
        }
        for _ in now.1..dest.1 {
            self.press(gamepad::Right);
        }
        assert_eq!(cursor(self), dest, "cannot reach {name}");
        if dest.0 >= 4 {
            // Validate the owning panel. Layer and timeline rows have independent
            // scroll handles, leaving zero-height placeholders in the inspector.
            let (scroll, index) = self.v.update(|w, cx| {
                let ws = &self.view.read(cx).studio.as_ref().unwrap().work;
                let frame = ws.frame(w);
                if frame.tree > 0. && dest.0 == MENU_ROWS {
                    (ws.scroller(Some(Area::Tree)).0.clone(), 0)
                } else if frame.timeline > 0.
                    && matches!(ws.rows[dest.0][0].action, Action::Track(_))
                {
                    let first = ws
                        .rows
                        .iter()
                        .position(|r| {
                            matches!(r.first().map(|b| &b.action), Some(Action::Track(_)))
                        })
                        .unwrap();
                    (ws.timeline_scroll.clone(), dest.0 - first)
                } else {
                    let (scroll, start) = ws.scroller(ws.area(w));
                    (scroll.clone(), dest.0 - start)
                }
            });
            let item = scroll.bounds_for_item(index).expect("panel row");
            let bounds = scroll.bounds();
            assert!(
                item.size.height > px(0.)
                    && item.top() + scroll.offset().y < bounds.bottom()
                    && item.bottom() + scroll.offset().y > bounds.top(),
                "{name} outside panel: {item:?}, {bounds:?}, {:?}",
                scroll.offset()
            );
        }
        self.press(gamepad::Confirm);
        assert_eq!(self.read(|ws| ws.problem.clone()), None, "{name}");
    }

    fn panel(&mut self, pane: Pane) {
        self.choose("panel", |a| matches!(a, Action::Pane(p) if *p == pane));
    }
    fn pick(&mut self, id: &str) {
        self.choose(id, |a| matches!(a, Action::Pick(key) if key == id));
    }
    fn design(&mut self) -> Design {
        self.v
            .update(|_, cx| self.view.read(cx).session.current().clone())
    }
    fn start(&mut self) {
        self.choose("empty project", |a| {
            matches!(a, Action::Start(Preset::Blank))
        });
        self.choose("advanced", |a| matches!(a, Action::Mode(true)));
        self.panel(Pane::Structure);
        self.pick("title");
        self.choose("row", |a| {
            matches!(a, Action::Change(Edit::Wrap(Kind::Row)))
        });
        self.pick("title");
        self.choose("stack", |a| {
            matches!(a, Action::Change(Edit::Wrap(Kind::Stack)))
        });
        self.choose("banner", |a| {
            matches!(a, Action::Change(Edit::Insert(Kind::Banner)))
        });
    }
    fn cover(&mut self) {
        self.pick("row");
        self.choose("add cover", |a| {
            matches!(a, Action::Change(Edit::Insert(Kind::Cover)))
        });
        self.panel(Pane::Design);
        for step in (6..=19).rev() {
            self.choose("base width", |a| matches!(a, Action::Change(Edit::Appearance { style, portable: false, .. }) if style.width_percent == Some(step * 5)));
        }
        self.choose("portable", |a| matches!(a, Action::Portable));
        assert_eq!(self.read(|ws| ws.sample_width(1280, 16.)), 960);
        self.choose("25% from inherited 30%", |a| matches!(a, Action::Change(Edit::Appearance { style, portable: true, .. }) if style.width_percent == Some(25)));
        self.choose("base", |a| matches!(a, Action::Portable));
        assert_eq!(self.read(|ws| ws.sample_width(1280, 16.)), 1280);
        let doc = self.design();
        let root = &doc.scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root;
        assert_eq!(
            root.find("row").unwrap().children.last().unwrap().id,
            "cover"
        );
        let cover = root.find("cover").unwrap();
        assert_eq!(cover.style.width_percent, Some(30));
        assert_eq!(
            cover.appearance(true),
            Style {
                width_percent: Some(25),
                ..Style::default()
            }
        );
        self.panel(Pane::Preview);
        self.choose("1280", |a| matches!(a, Action::Width(1280)));
        for zoom in (105..=150).step_by(5) {
            self.choose("zoom", |a| matches!(a, Action::Zoom(z) if *z == zoom));
        }
        self.choose("reset zoom", |a| matches!(a, Action::Zoom(100)));
        self.panel(Pane::Structure);
    }
    fn wide_title_and_actions(&mut self) {
        self.panel(Pane::Preview);
        self.choose("ultrawide", |a| matches!(a, Action::Width(2520)));
        for zoom in (105..=125).step_by(5) {
            self.choose("zoom", |a| matches!(a,Action::Zoom(z) if *z == zoom));
        }
        self.v.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        // The cover is capped at 24 rem here. Both rows occupy 3 rem.
        let expected = f32::from(self.v.debug_bounds("scene-cover").unwrap().size.height) / 8.;
        for id in ["scene-title", "scene-actions"] {
            let actual = f32::from(self.v.debug_bounds(id).unwrap().size.height);
            assert!(
                (actual - expected).abs() <= 1.,
                "{id} expected {expected}, found {actual}"
            );
        }
        self.choose("normal", |a| matches!(a, Action::Zoom(100)));
        self.choose("return", |a| matches!(a, Action::Width(1280)));
    }

    fn type_value(&mut self, text: &str) {
        self.v.simulate_keystrokes("ctrl-a");
        self.v.simulate_input(text);
        self.v.run_until_parked();
    }
    fn components(&mut self) {
        self.choose("name", |a| matches!(a, Action::Details));
        let original = self.design();
        self.type_value("../invalid");
        self.press(gamepad::Confirm);
        assert!(
            self.read(|ws| ws.form.is_some() && ws.problem.is_some()),
            "invalid name lost"
        );
        assert_eq!(self.design(), original);
        assert_eq!(
            self.read(|ws| ws.problem.clone()),
            Some(t("addons.scene.invalid_text"))
        );
        self.type_value("Orion");
        self.v.simulate_keystrokes("enter");
        self.v.run_until_parked();
        assert!(!self.read(|ws| ws.form.is_some()));
        let doc = self.design();
        let root = &doc.scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root;
        assert_eq!(
            root.find("layer").unwrap().caption.as_deref(),
            Some("Orion")
        );
        self.choose("link", |a| matches!(a, Action::Change(Edit::Link { .. })));
        self.choose("name and rights", |a| matches!(a, Action::Details));
        self.type_value("Orion Layer");
        self.press(gamepad::Down);
        self.type_value("CC0-1.0");
        self.press(gamepad::Down);
        self.type_value("Irori Test");
        self.press(gamepad::Confirm);
        let doc = self.design();
        let c = &doc.scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .components["card"];
        assert_eq!(c.name, "Orion Layer");
        assert_eq!(c.license, "CC0-1.0");
        assert_eq!(c.credits, "Irori Test");
        self.choose("copy", |a| matches!(a, Action::Change(Edit::Duplicate)));
        self.panel(Pane::Design);
        self.choose("shared", |a| matches!(a, Action::Shared));
        self.choose("shared position", |a| matches!(a, Action::Change(Edit::Appearance { shared: true, style, .. }) if style.x_percent == Some(5)));
        self.choose("individual", |a| matches!(a, Action::Shared));
        self.choose("individual position", |a| matches!(a, Action::Change(Edit::Appearance { shared: false, style, .. }) if style.x_percent == Some(10)));
        let design = self.design();
        let prepared = design.scenes["desktop.game"]
            .prepare("desktop.game")
            .unwrap();
        let root = prepared.root.as_ref().unwrap();
        assert_eq!(root.find("layer").unwrap().style.x_percent, Some(5));
        let selected = self.read(|ws| ws.selected.clone());
        assert_eq!(root.find(&selected).unwrap().style.x_percent, Some(10));
        for rem in [53., 60., 80., 140.] {
            let plan = geometry::resolve(
                &prepared,
                geometry::Viewport::content(rem * 16., 16.),
                Facts::default(),
                &Default::default(),
                geometry::intrinsic,
            )
            .unwrap();
            let a = plan.get("layer").unwrap().rect;
            let b = plan.get(&selected).unwrap().rect;
            assert!(a.x < b.x && b.y + b.height <= a.y);
            assert_eq!(plan.caption_conflict(root), None);
            let mut old = plan;
            let base = old.get("title").unwrap().rect;
            old.nodes.iter_mut().find(|p| p.id == "layer").unwrap().rect = base;
            assert_eq!(old.caption_conflict(root), Some(("layer", "title")));
        }
        self.panel(Pane::Structure);
        self.choose("unlink", |a| matches!(a, Action::Change(Edit::Unlink)));
        assert_ne!(self.design(), design);
        self.press(gamepad::Alt);
        assert_eq!(self.design(), design);
    }

    fn animate(&mut self) {
        self.panel(Pane::Motion);
        self.pick("cover");
        self.choose("select", |a| matches!(a, Action::Event(Event::Select)));
        self.choose("expressive", |a| matches!(a, Action::Change(Edit::Transition(rule)) if *rule == Rule::preset(Event::Select, "cover", true)));
        let design = self.design();
        let motion = design.scenes["desktop.game"].motion.as_ref().unwrap();
        assert_eq!(
            motion.rules,
            vec![Rule::preset(Event::Select, "cover", true)]
        );
        self.choose("replay at quarter speed", |a| {
            matches!(a, Action::Play(Play::Running(_, true)))
        });
        self.v.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        assert!(
            self.read(|ws| matches!(ws.play.get(), Play::Stop)),
            "reduced motion must stop preview"
        );
        self.panel(Pane::Design);
        let closed = self.read(|ws| ws.rows.len());
        self.choose("show profile options", |a| matches!(a, Action::Options));
        assert!(self.read(|ws| ws.rows.len()) > closed);
        self.choose(
            "expose intensity",
            |a| matches!(a, Action::Change(Edit::Options(opt)) if opt.intensity == Some(75)),
        );
        let options = self.design().scenes["desktop.game"].options;
        assert_eq!(options.intensity, Some(75));
        assert_eq!(
            options.cover_right, None,
            "manual order must survive intensity edits"
        );
        self.choose("simple", |a| matches!(a, Action::Mode(false)));
        self.choose("advanced", |a| matches!(a, Action::Mode(true)));
        assert_eq!(
            self.design().scenes["desktop.game"]
                .motion
                .as_ref()
                .unwrap(),
            motion
        );
    }

    fn save_reopen_and_install(&mut self) {
        use crate::host::pack_theme::{load_installed_pack, media};
        let temp = tempfile::tempdir().unwrap();
        let draft = temp.path().join("Orion author.irori-draft");
        let zip = temp.path().join("Orion test.irori-pack.zip");
        let profile = temp.path().join("Fresh profile");
        let original = self.design();
        let expected = &original.scenes["desktop.game"];
        click(self.v, "studio-save");
        self.v.simulate_new_path_selection(|_| Some(draft.clone()));
        settle(self.v, &self.view);
        assert!(draft.is_file(), "draft missing");

        // Alter the scene first to prove the file was actually reopened.
        self.choose("clear layout", |a| matches!(a, Action::Restore));
        assert!(!self.design().scenes.contains_key("desktop.game"));
        click(self.v, "studio-start");
        click(self.v, "studio-load");
        self.v.simulate_path_prompt_response(|_| Some(vec![draft]));
        settle(self.v, &self.view);
        if self.v.update(|_, cx| {
            self.view
                .read(cx)
                .studio
                .as_ref()
                .unwrap()
                .pending
                .is_some()
        }) {
            click(self.v, "studio-yes");
        }
        assert_eq!(&self.design().scenes["desktop.game"], expected);
        click(self.v, "share-review");
        settle(self.v, &self.view);
        assert!(self.v.update(|_, cx| self.view.read(cx).ready.is_some()));
        click(self.v, "share-check");
        settle(self.v, &self.view);
        assert!(
            self.v
                .update(|_, cx| self.view.read(cx).ready.as_ref().unwrap().passed)
        );
        click(self.v, "share-save");
        self.v.simulate_new_path_selection(|_| Some(zip.clone()));
        settle(self.v, &self.view);
        let installed = irori_packs::PacksService::new(profile.clone())
            .install_zip(&zip)
            .unwrap();
        let id = &installed.manifest.id;
        let loaded = load_installed_pack(&profile, id).expect("fresh service reads installed ZIP");
        assert_eq!(
            loaded.manifest.extra["scenes"]["desktop.game"],
            serde_json::to_value(expected).unwrap()
        );
        let compiled = media::prepare(loaded, true);
        assert_eq!(
            compiled.scenes.0["desktop.game"],
            expected.prepare("desktop.game").unwrap()
        );
    }
    fn layer(&mut self) {
        self.pick("stack");
        self.choose("layer", |a| {
            matches!(a, Action::Change(Edit::Insert(Kind::Layer)))
        });
        self.choose("caption", |a| matches!(a, Action::Details));
        assert!(self.read(|ws| ws.form.is_some()));
    }
}

pub(super) fn layout_player(
    cx: &mut TestAppContext,
) -> (VisualTestContext, Entity<Sheet>, irori_services::Backend) {
    cx.executor().allow_parking();
    ensure_test_paths();
    let backend = irori_services::Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::host::init(backend.clone(), cx);
        crate::tests::init(cx);
        cx.set_reduce_motion(true);
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            let browser = cx.new(|_| SceneHost);
            cx.new(|cx| Root::new(browser, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    v.simulate_resize(size(px(1280.), px(800.)));
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let screen = Screen::new(d.seed.clone());
        open(d, Some(screen), true, w, cx)
    });
    click(&mut v, "studio-template");
    settle(&mut v, &view);
    click(&mut v, "studio-layout");
    (v, view, backend)
}

#[gpui_kit::test]
fn orion_from_blank_with_controller(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    p.start();
    p.layer();
    let draft = p.design();
    let cursor = p.read(|ws| ws.cursor);
    p.press(gamepad::Down);
    assert_eq!(p.read(|ws| ws.cursor), cursor, "the hidden inspector moved");
    p.press(gamepad::Back);
    assert!(
        !p.read(|ws| ws.form.is_some()),
        "back must only close the caption form"
    );
    assert_eq!(draft, p.design());
    p.choose("reopen caption", |a| matches!(a, Action::Details));
    p.type_value("Discard this");
    p.v.simulate_keystrokes("escape");
    p.v.run_until_parked();
    assert!(!p.read(|ws| ws.form.is_some()));
    assert_eq!(draft, p.design());
    p.components();
    p.cover();
    p.wide_title_and_actions();
    p.animate();
    p.save_reopen_and_install();
    assert_eq!(before, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn inspect_game_at_target_size_without_changing_the_design(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    let rem = p.v.update(|w, _| w.rem_size());
    p.choose("blank", |a| matches!(a, Action::Start(Preset::Blank)));
    let project = p.design();
    p.panel(Pane::Preview);
    p.choose("desktop", |a| matches!(a, Action::Width(1280)));
    let area = |p: &mut Player<'_>, id| {
        p.v.debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    assert!(area(&mut p, "game-details").top() > area(&mut p, "game-install-setup").top());
    p.choose("uninstalled", |a| {
        matches!(a, Action::Sample(Sample::Uninstalled))
    });
    assert!(area(&mut p, "game-details").top() < area(&mut p, "game-install-setup").top());
    assert!(area(&mut p, "focus-bento-grid").right() < area(&mut p, "game-details").left());
    click(p.v, "studio-info-tabs-0");
    assert_eq!(p.read(|ws| ws.selected.clone()), "information");
    p.choose("actual", |a| matches!(a, Action::ActualSize));
    assert_eq!(area(&mut p, "scene-root").size.width, px(1280.));
    let clip = area(&mut p, "scene-drop-area");
    let info = area(&mut p, "game-tabs-bar");
    assert!(
        info.top() >= clip.top() && info.bottom() <= clip.bottom(),
        "{info:?} in {clip:?}"
    );
    let scroll = p.read(|ws| ws.canvas_scroll.clone());
    let start = scroll.offset();
    p.choose("right", |a| matches!(a, Action::Pan(1, 0)));
    assert!(scroll.offset().x < start.x);
    p.choose("down", |a| matches!(a, Action::Pan(0, 1)));
    assert!(
        scroll.offset().y < start.y,
        "start {start:?}, now {:?} max {:?} frame {clip:?} info {info:?}",
        scroll.offset(),
        scroll.max_offset()
    );
    p.choose("fit", |a| matches!(a, Action::ActualSize));
    assert_eq!(scroll.offset().x, px(0.));
    assert!(area(&mut p, "scene-root").size.width <= clip.size.width);
    for zoom in (105..=150).step_by(5) {
        p.choose("scale", |a| matches!(a,Action::Zoom(n) if *n==zoom));
    }
    assert!(area(&mut p, "game-details").top() > area(&mut p, "game-timeline").bottom());
    for state in [Sample::Empty, Sample::Loading, Sample::Error] {
        p.choose("state", |a| matches!(a,Action::Sample(s) if *s==state));
        assert!(p.v.debug_bounds("focus-bento-grid").is_none());
    }
    assert_eq!(p.v.update(|w, _| w.rem_size()), rem);
    assert_eq!(p.design(), project);
    assert_eq!(before, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn portable_controller_steps_keep_focus_and_restore_only_the_selected_field(
    cx: &mut TestAppContext,
) {
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.pick("cover");
    p.choose("link", |a| matches!(a, Action::Pane(Pane::Structure)));
    p.choose("component", |a| {
        matches!(a, Action::Change(Edit::Link { .. }))
    });
    p.panel(Pane::Design);
    p.choose("portable", |a| matches!(a, Action::Portable));
    let inherited = p.design();
    let source = |p: &mut Player<'_>, key: &str| {
        p.read(|ws| {
            let b = ws
                .rows
                .iter()
                .flatten()
                .find(|b| b.origin.is_some() && b.label.starts_with(t(key).as_ref()))
                .unwrap_or_else(|| panic!("missing source for {key}"));
            (b.origin.clone().unwrap(), b.label.clone(), b.read_only())
        })
    };
    let component = t("addons.scene.origin.component");
    let portable = t("addons.scene.block.game.play_with.portable");
    let (origin, value, read_only) = source(&mut p, "addons.scene.maximum");
    assert_eq!(origin, format!("{component} · {portable}"));
    assert!(value.contains("7 rem") && read_only);
    let (origin, value, read_only) = source(&mut p, "addons.scene.minimum");
    assert_eq!(origin, t("settings.addons.slots.default_option"));
    assert!(value.contains(t("addons.scene.origin.auto").as_ref()) && read_only);
    let (origin, _, read_only) = source(&mut p, "settings.pair.width");
    assert_eq!(origin, component);
    assert!(read_only);
    p.choose("inset",|a|matches!(a,Action::Change(Edit::Appearance{style,portable:true,shared:false}) if style.inset == Some(0.25)));
    p.press(gamepad::Confirm);
    let inset = |p: &mut Player<'_>| {
        p.design().scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root
            .find("cover")
            .unwrap()
            .appearance(true)
            .inset
    };
    assert_eq!(inset(&mut p), Some(0.5), "the second step activated Reset");
    let (origin, _, read_only) = source(&mut p, "addons.scene.inset");
    assert_eq!(
        origin,
        format!("{} · {portable}", t("addons.scene.origin.instance"))
    );
    assert!(!read_only);
    p.press(gamepad::Left);
    p.press(gamepad::Confirm);
    assert_eq!(p.design(), inherited);
    p.press(gamepad::Confirm);
    assert_eq!(p.design(), inherited);
    assert_eq!(backend.settings.app().ui.pack_slots, before);
}

#[path = "simple.rs"]
mod simple;

mod compact;
mod moves;
mod viewport;

mod playback;

mod r30;

mod inspector;
mod r31;
