//! Hook seam for rendering freeform `composition.version: 2` scenes from
//! `irori-ui-widgets` without adding workspace dependencies to `feature-*`
//! leaves (preserving Fan-Out <= 10 across Desktop and Big Screen).

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AnyElement, App, SharedString, Window};
use irori_core::{GameId, GameInfo};
use irori_packs::scenes::v2::{InputMode, PreparedV2};
use serde_json::Value;

use super::Hooks;

type GameCallback = Rc<dyn Fn(Arc<GameInfo>, &mut Window, &mut App)>;
type GameIdCallback = Rc<dyn Fn(GameId, &mut Window, &mut App)>;
type WindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;
type NativeGridFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type DesktopSceneData = (Arc<[Arc<GameInfo>]>, Option<Arc<GameInfo>>, SharedString);

/// Host-supplied callbacks and data bindings passed into the v2 scene runtime.
#[derive(Clone)]
pub struct V2SceneInput {
    pub scene_id: &'static str,
    pub prepared: Arc<PreparedV2>,
    pub games: Arc<[Arc<GameInfo>]>,
    pub selected: Option<Arc<GameInfo>>,
    pub active_filter: SharedString,
    pub options: Option<Arc<BTreeMap<String, Value>>>,
    pub input_mode: InputMode,
    pub is_big_screen: bool,
    pub on_select: Option<GameCallback>,
    pub on_open_game: Option<GameIdCallback>,
    pub on_play_game: Option<GameCallback>,
    pub on_open_search: Option<WindowCallback>,
    pub on_open_appearance: Option<WindowCallback>,
    pub native_grid: Option<NativeGridFn>,
    /// Optional monotonic `(seq, input)` gamepad command routed from Big Screen.
    pub pending_gamepad: Option<(u64, crate::gamepad::GamepadInput)>,
}

impl V2SceneInput {
    /// Render a desktop pointer-mode `composition.version: 2` scene when the
    /// active pack defines a v2 scene for `scene_id` with layout enabled.
    /// Leaves `native_body` untouched when returning `None`.
    pub fn render_desktop(
        scene_id: &'static str,
        data: DesktopSceneData,
        native_body: Option<&mut Option<AnyElement>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (prepared, options) = crate::pack_theme::scene::desktop_v2(scene_id, cx)?;
        let (games, selected, active_filter) = data;
        let native_grid = native_body.and_then(Option::take).map(|body| {
            let cell = Rc::new(std::cell::RefCell::new(Some(body)));
            Rc::new(move |_: &mut Window, _: &mut App| {
                use gpui_kit::{IntoElement as _, div};
                cell.borrow_mut()
                    .take()
                    .unwrap_or_else(|| div().into_any_element())
            }) as Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>
        });
        let on_open_search = cx
            .try_global::<Hooks>()
            .and_then(|h| h.open_command_palette.clone())
            .map(|open| Rc::new(move |w: &mut Window, cx: &mut App| open(w, cx)) as WindowCallback);
        Self {
            scene_id,
            prepared,
            games,
            selected,
            active_filter,
            options,
            input_mode: InputMode::Pointer,
            is_big_screen: false,
            on_select: None,
            on_open_game: None,
            on_play_game: None,
            on_open_search,
            on_open_appearance: None,
            native_grid,
            pending_gamepad: None,
        }
        .render(window, cx)
    }

    /// Render this pre-compiled `composition.version: 2` scene when the v2
    /// runtime hook is installed by `crates/irori`.
    pub fn render(self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let f = cx.try_global::<Hooks>().and_then(|h| h.v2_scene)?;
        Some(f(self, window, cx))
    }
}

pub(crate) type V2SceneFn = fn(V2SceneInput, &mut Window, &mut App) -> AnyElement;

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, OnceLock};

    use gpui_kit::{IntoElement as _, TestAppContext, div};
    use irori_core::Paths;
    use irori_packs::PacksService;
    use irori_packs::composition::PackComposition;
    use irori_packs::scenes::v2::{EvalContext, LibraryBinding, SessionBinding};
    use irori_services::Backend;
    use irori_settings_schema::settings::PackSlotsPrefs;
    use serde_json::json;

    use super::*;
    use crate::hooks::Hooks;

    type CapturedScene = (Option<Arc<BTreeMap<String, Value>>>, bool);
    static CAPTURED: OnceLock<Mutex<Option<CapturedScene>>> = OnceLock::new();

    fn capture_hook(input: V2SceneInput, _w: &mut Window, _cx: &mut App) -> AnyElement {
        let eval_ctx = EvalContext {
            game: None,
            library: LibraryBinding {
                total_count: 0,
                filtered_count: 0,
                installed_count: 0,
                active_filter: "",
            },
            session: SessionBinding {
                clock_hm: "12:00",
                active_downloads: 0,
                controller_connected: false,
            },
            options: input.options.as_deref(),
            state: None,
            ext_data: None,
        };
        let when_result = input
            .prepared
            .root
            .children
            .first()
            .and_then(|c| c.when_expr.as_ref())
            .is_some_and(|expr| expr.eval_bool(&eval_ctx));
        *CAPTURED.get_or_init(|| Mutex::new(None)).lock().unwrap() =
            Some((input.options.clone(), when_result));
        div().into_any_element()
    }

    fn ensure_test_paths() {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        });
    }

    #[gpui_kit::test]
    fn render_desktop_threads_resolved_pack_options_for_when_expressions(cx: &mut TestAppContext) {
        ensure_test_paths();
        cx.executor().allow_parking();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");

        let pack_id = "community.v2-desktop-opts";
        let packs_root = Paths::get().data.join("packs");
        let pack_dir = packs_root.join(pack_id);
        std::fs::create_dir_all(&pack_dir).unwrap();
        let manifest_json = r##"{
            "manifest_version": 2,
            "id": "community.v2-desktop-opts",
            "name": "V2 Desktop Options",
            "version": "1.0.0",
            "targets": ["desktop"],
            "seed": {
                "mode": "dark",
                "background": "#101218",
                "surface": "#181c26",
                "foreground": "#f1f3f5",
                "accent": "#ff6b2c"
            },
            "options": {
                "version": 1,
                "fields": [
                    {
                        "id": "density_mode",
                        "label": "Density",
                        "target": "desktop.card.density",
                        "control": {
                            "type": "select",
                            "default": "comfortable",
                            "choices": [
                                { "value": "compact", "label": "Compact" },
                                { "value": "comfortable", "label": "Comfortable" }
                            ]
                        }
                    }
                ]
            },
            "scenes": {
                "desktop.library": {
                    "composition": {
                        "version": 2,
                        "root": {
                            "id": "root",
                            "kind": "column",
                            "children": [
                                {
                                    "id": "compact-only",
                                    "kind": "title",
                                    "when": "options.density_mode == 'compact'"
                                }
                            ]
                        }
                    }
                }
            }
        }"##;
        std::fs::write(pack_dir.join("manifest.json"), manifest_json).unwrap();

        let slots = PackSlotsPrefs {
            primary_pack: Some(pack_id.into()),
            ..Default::default()
        };
        let svc = PacksService::for_paths(Paths::get());
        let manifest = svc.get_installed(pack_id).unwrap().manifest;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::init(backend.clone(), cx);
            cx.set_global(Hooks {
                v2_scene: Some(capture_hook),
                ..Default::default()
            });
        });
        backend.settings.update_app(|app| {
            app.ui.pack_slots = slots.clone();
            app.ui.scenes.update("desktop.library", |c| {
                c.layout = true;
                c.motion = false;
            });
        });

        let win = cx.add_empty_window();

        // 1. Default option ("comfortable"): options.density_mode == 'compact' evaluates false.
        let (prepared_default, _) =
            crate::pack_theme::load_desktop_assets(&PackComposition::saved(&svc, &slots));
        win.update(|window, cx| {
            crate::pack_theme::stage_prepared_pack(prepared_default, cx);
            let rendered = V2SceneInput::render_desktop(
                "desktop.library",
                (Arc::from([]), None, SharedString::default()),
                None,
                window,
                cx,
            );
            assert!(rendered.is_some());
        });
        let (opts1, eval1) = CAPTURED.get().unwrap().lock().unwrap().take().unwrap();
        assert_eq!(
            opts1.as_deref().and_then(|m| m.get("density_mode")),
            Some(&json!("comfortable"))
        );
        assert!(!eval1);

        // 2. Saved option ("compact"): reloaded off-thread and evaluated true in render_desktop.
        svc.change_option(&manifest, "density_mode", Some(json!("compact")))
            .unwrap();
        let (prepared_compact, _) =
            crate::pack_theme::load_desktop_assets(&PackComposition::saved(&svc, &slots));
        win.update(|window, cx| {
            crate::pack_theme::stage_prepared_pack(prepared_compact, cx);
            let rendered = V2SceneInput::render_desktop(
                "desktop.library",
                (Arc::from([]), None, SharedString::default()),
                None,
                window,
                cx,
            );
            assert!(rendered.is_some());
        });
        let (opts2, eval2) = CAPTURED.get().unwrap().lock().unwrap().take().unwrap();
        assert_eq!(
            opts2.as_deref().and_then(|m| m.get("density_mode")),
            Some(&json!("compact"))
        );
        assert!(eval2);

        // Clean up shared test state.
        backend.settings.update_app(|app| {
            app.ui.pack_slots = PackSlotsPrefs::default();
            app.ui.scenes.update("desktop.library", |c| {
                *c = Default::default();
            });
        });
        cx.update(|cx| crate::pack_theme::stage_prepared_pack(None, cx));
    }
}
