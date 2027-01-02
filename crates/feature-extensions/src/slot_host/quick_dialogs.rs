//! Live event-driven GPUI UI bridge (`ExtUiBridge`), quick extension dialogs
//! (`ui.confirm`, `ui.prompt`, `ui.choose`, `ui.copy`, `ui.notify`,
//! `ui.open_surface`), OAuth callback registry, and shell game-action hook.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    WindowExt as _,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, BorrowAppContext as _, ClipboardItem, ElementId, IntoElement,
    ParentElement as _, PathPromptOptions, Styled as _, Window,
};
use irori_addon_options::{FilePickKind, FilePickPermission};
use irori_core::{GameId, Runner, cmd_spec::CancellationToken};
use irori_extensions::ui_slot::surface::{parse_surface_frame, sanitize_clean_text};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ConfirmModalSpec, ModalShellSpec, close_modal_button,
    modal_footer, muted_xs, open_confirm_modal, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, nav, toast};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

pub const MAX_COPY_CHARS: usize = 100_000;
pub const MAX_LABEL_CHARS: usize = 40;
pub const MAX_CHOOSE_ITEMS: usize = 50;
pub const MAX_NOTIFY_BODY_CHARS: usize = 500;
pub const MAX_ACTION_ARGS_BYTES: usize = 2 * 1024;

type GameActionCb = Arc<dyn Fn(&str, GameId, &mut Window, &mut App) + Send + Sync>;
type SelectedCb = Arc<dyn Fn(&[String]) + Send + Sync>;

#[derive(Clone, Default)]
pub struct ExtAppCallbacks {
    pub on_game_action: Option<GameActionCb>,
    pub on_selected: Option<SelectedCb>,
}

pub(crate) enum UiBridgeReq {
    PickPath {
        perm: Option<FilePickPermission>,
        save_as: Option<String>,
        reply: oneshot::Sender<Option<PathBuf>>,
    },
    Confirm {
        title: String,
        body: String,
        danger: bool,
        reply: oneshot::Sender<bool>,
    },
    OpenUrl(String),
    UiRpc {
        ext_id: String,
        method: String,
        params: Value,
        has_gesture: bool,
        reply: oneshot::Sender<Result<Value>>,
    },
}

#[derive(Default)]
pub struct ExtUiBridge {
    tx: RwLock<Option<mpsc::UnboundedSender<UiBridgeReq>>>,
    pub(crate) callbacks: RwLock<ExtAppCallbacks>,
    oauth: Mutex<HashMap<String, oneshot::Sender<Value>>>,
}

static UI_BRIDGE: OnceLock<Arc<ExtUiBridge>> = OnceLock::new();
pub fn ui_bridge() -> Arc<ExtUiBridge> {
    Arc::clone(UI_BRIDGE.get_or_init(|| Arc::new(ExtUiBridge::default())))
}

impl ExtUiBridge {
    pub fn set_callbacks(&self, cbs: ExtAppCallbacks) {
        if let Ok(mut g) = self.callbacks.write() {
            *g = cbs;
        }
    }
    pub(crate) fn send(&self, req: UiBridgeReq) -> bool {
        self.tx
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|tx| tx.send(req).is_ok()))
            .unwrap_or(false)
    }
    pub fn register_oauth(&self, ext_id: &str) -> oneshot::Receiver<Value> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut g) = self.oauth.lock() {
            g.insert(ext_id.to_owned(), tx);
        }
        rx
    }
    pub fn deliver_oauth_callback(&self, ext_id: &str, raw_url: &str) -> bool {
        let Some(tx) = self.oauth.lock().ok().and_then(|mut g| g.remove(ext_id)) else {
            return false;
        };
        let mut out =
            serde_json::Map::from_iter([("url".into(), Value::String(raw_url.to_owned()))]);
        if let Some((_, q)) = raw_url.split_once('?') {
            for (k, v) in q.split('&').filter_map(|p| p.split_once('=')) {
                out.insert(k.to_owned(), Value::String(v.to_owned()));
            }
        }
        tx.send(Value::Object(out)).is_ok()
    }
    pub(crate) fn request_sync<T: Send + 'static>(
        &self,
        make: impl FnOnce(oneshot::Sender<T>) -> UiBridgeReq,
    ) -> Option<T> {
        let (tx, rx) = oneshot::channel();
        self.send(make(tx))
            .then(|| rx.blocking_recv().ok())
            .flatten()
    }
    pub async fn dispatch_ui_rpc(
        &self,
        ext_id: String,
        method: String,
        params: Value,
        has_gesture: bool,
    ) -> Result<Value> {
        let (tx, rx) = oneshot::channel();
        ensure!(
            self.send(UiBridgeReq::UiRpc {
                ext_id,
                method,
                params,
                has_gesture,
                reply: tx
            }),
            "active window unavailable"
        );
        rx.await.context("UI RPC window closed")?
    }
}

pub fn attach_ui_bridge(window: &mut Window, cx: &mut App) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    if let Ok(mut g) = ui_bridge().tx.write() {
        *g = Some(tx);
    }
    window
        .spawn(cx, async move |cx| {
            while let Some(req) = rx.recv().await {
                if let Err(e) = cx.update(|w, cx| handle_bridge_req(req, w, cx)) {
                    tracing::debug!("ext UI bridge closed: {e:#}");
                    break;
                }
            }
        })
        .detach();
}

pub(crate) fn run_game_cb(game_key: &str, which: &str, window: &mut Window, cx: &mut App) {
    let Some((store, app)) = game_key.split_once(':') else {
        return;
    };
    let Some(runner) = Runner::from_id(store) else {
        return;
    };
    let id = GameId::new(runner, app);
    if let Some(cb) = ui_bridge()
        .callbacks
        .read()
        .ok()
        .and_then(|g| g.on_game_action.clone())
    {
        cb(which, id, window, cx);
    } else if which == "settings" {
        nav::navigate(nav::Route::GameSettings(id, "general".into()), cx);
    }
}

fn show_confirm(
    title: String,
    body: String,
    danger: bool,
    on_ok: impl Fn(&mut Window, &mut App) + 'static,
    w: &mut Window,
    cx: &mut App,
) {
    let ic = if danger {
        IconName::TriangleAlert
    } else {
        IconName::CircleQuestionMark
    };
    let spec = ConfirmModalSpec::new(
        "ext-confirm",
        ic,
        title.into(),
        body.into(),
        t("settings.addons.action.cancel"),
        t("settings.addons.ext.confirm"),
    )
    .danger(danger);
    open_confirm_modal(spec, Rc::new(on_ok), w, cx);
}

fn send_reply<T>(tx: oneshot::Sender<T>, val: T) {
    if tx.send(val).is_err() {
        tracing::debug!("ext UI bridge reply dropped");
    }
}

fn handle_bridge_req(req: UiBridgeReq, w: &mut Window, cx: &mut App) {
    match req {
        UiBridgeReq::OpenUrl(url) => cx.open_url(&url),
        UiBridgeReq::PickPath {
            perm,
            save_as,
            reply,
        } => {
            if let Some(name) = save_as {
                let rx = cx.prompt_for_new_path(Path::new("."), Some(&name));
                w.spawn(cx, async move |_| {
                    send_reply(reply, rx.await.ok().and_then(Result::ok).flatten())
                })
                .detach();
            } else if let Some(perm) = perm {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: perm.kind == FilePickKind::File,
                    directories: perm.kind == FilePickKind::Folder,
                    multiple: false,
                    prompt: (!perm.purpose.is_empty()).then(|| perm.purpose.into()),
                });
                w.spawn(cx, async move |_| {
                    send_reply(
                        reply,
                        rx.await
                            .ok()
                            .and_then(Result::ok)
                            .flatten()
                            .and_then(|v| v.into_iter().next()),
                    )
                })
                .detach();
            }
        }
        UiBridgeReq::Confirm {
            title,
            body,
            danger,
            reply,
        } => {
            let slot = Rc::new(RefCell::new(Some(reply)));
            show_confirm(
                title,
                body,
                danger,
                move |_, _| {
                    if let Some(tx) = slot.borrow_mut().take() {
                        send_reply(tx, true);
                    }
                },
                w,
                cx,
            );
        }
        UiBridgeReq::UiRpc {
            ext_id,
            method,
            params,
            has_gesture,
            reply,
        } => {
            let op = method.strip_prefix("host.").unwrap_or(&method);
            let m = backend(cx)
                .ext_host
                .registered_manifest(&irori_extensions::WorkerKey::default_slot(&ext_id));
            let ext_name = m
                .as_ref()
                .map_or_else(|| ext_id.clone(), |x| x.name.clone());
            let own: HashSet<String> = m
                .map(|x| x.commands.into_iter().map(|c| c.action_id).collect())
                .unwrap_or_default();
            if matches!(op, "ui.confirm" | "ui.prompt" | "ui.choose") {
                if let Err(e) = with_quick(cx, |g| g.gate.acquire(&ext_id)) {
                    send_reply(reply, Err(e));
                    return;
                }
                open_interactive_dialog(&ext_id, &ext_name, op, &params, reply, w, cx);
            } else {
                let res = dispatch_ui_op(&ext_id, &own, has_gesture, op, &params, w, cx)
                    .map(|o| o.unwrap_or(Value::Null));
                send_reply(reply, res);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChooseOption {
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotifyPayload {
    pub title: Option<String>,
    pub message: String,
    pub system: bool,
    pub action_label: Option<String>,
    pub action_command: Option<String>,
    pub action_args: Option<Value>,
}

#[derive(Default)]
pub(crate) struct QuickDialogGate(HashMap<String, CancellationToken>);
impl QuickDialogGate {
    pub fn acquire(&mut self, ext_id: &str) -> Result<CancellationToken> {
        ensure!(
            !self.0.contains_key(ext_id),
            "extension `{ext_id}` already has an open dialog"
        );
        let tok = CancellationToken::new();
        self.0.insert(ext_id.to_owned(), tok.clone());
        Ok(tok)
    }
    pub fn release(&mut self, ext_id: &str) {
        self.0.remove(ext_id);
    }
    pub fn cancel_for_extension(&mut self, ext_id: &str) {
        if let Some(t) = self.0.remove(ext_id) {
            t.cancel();
        }
    }
    #[cfg(test)]
    pub fn is_open(&self, ext_id: &str) -> bool {
        self.0.contains_key(ext_id)
    }
}

#[derive(Default)]
pub(crate) struct NotifyLimiter(HashMap<String, (f64, Instant, Option<Instant>)>);
impl NotifyLimiter {
    pub fn check_in_app(&mut self, ext_id: &str, now: Instant) -> bool {
        let (tok, last, _) = self.0.entry(ext_id.to_owned()).or_insert((5.0, now, None));
        *tok = (*tok + now.saturating_duration_since(*last).as_secs_f64() * 0.5).min(5.0);
        *last = now;
        let ok = *tok >= 1.0;
        if ok {
            *tok -= 1.0;
        }
        ok
    }
    pub fn check_system(&mut self, ext_id: &str, focused: bool, now: Instant) -> bool {
        if focused {
            return false;
        }
        let (_, _, last) = self.0.entry(ext_id.to_owned()).or_insert((5.0, now, None));
        if last.is_some_and(|p| now.saturating_duration_since(p) < Duration::from_secs(30)) {
            return false;
        }
        *last = Some(now);
        true
    }
}

fn opt_clean(f: &str, raw: Option<&str>, max: usize) -> Result<Option<String>> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| sanitize_clean_text(f, s, max, false))
        .transpose()
}
fn sf<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

pub(crate) fn validate_copy_request(
    text: &str,
    label: Option<&str>,
    has_gesture: bool,
) -> Result<(String, Option<String>)> {
    ensure!(has_gesture, "ui.copy requires a live user gesture");
    Ok((
        sanitize_clean_text("ui.copy.text", text, MAX_COPY_CHARS, true)?,
        opt_clean("ui.copy.label", label, MAX_LABEL_CHARS)?,
    ))
}

pub(crate) fn validate_choose_options(raw: Vec<ChooseOption>) -> Result<Vec<ChooseOption>> {
    ensure!(
        (1..=MAX_CHOOSE_ITEMS).contains(&raw.len()),
        "ui.choose requires 1..={MAX_CHOOSE_ITEMS} items"
    );
    let mut seen = HashSet::new();
    raw.into_iter()
        .map(|o| {
            let id = sanitize_clean_text("ui.choose.id", o.id.trim(), 128, false)?;
            let label = sanitize_clean_text("ui.choose.label", o.label.trim(), 120, false)?;
            ensure!(
                !id.is_empty() && !label.is_empty() && seen.insert(id.clone()),
                "invalid choose item"
            );
            Ok(ChooseOption {
                id,
                label,
                detail: opt_clean("ui.choose.detail", o.detail.as_deref(), 240)?,
            })
        })
        .collect()
}

pub(crate) fn validate_notify_payload(
    raw: NotifyPayload,
    own: &HashSet<String>,
) -> Result<NotifyPayload> {
    let title = opt_clean("ui.notify.title", raw.title.as_deref(), 120)?;
    let message = sanitize_clean_text(
        "ui.notify.message",
        &raw.message,
        MAX_NOTIFY_BODY_CHARS,
        true,
    )?;
    let action_label = opt_clean(
        "ui.notify.action.label",
        raw.action_label.as_deref(),
        MAX_LABEL_CHARS,
    )?;
    let ok = !message.trim().is_empty()
        && raw.action_command.as_ref().is_none_or(|c| own.contains(c))
        && raw
            .action_args
            .as_ref()
            .is_none_or(|a| serde_json::to_vec(a).is_ok_and(|b| b.len() <= MAX_ACTION_ARGS_BYTES));
    ensure!(ok, "invalid ui.notify payload");
    Ok(NotifyPayload {
        title,
        message,
        action_label,
        ..raw
    })
}

#[derive(Default)]
struct QuickUiGlobal {
    gate: QuickDialogGate,
    limiter: NotifyLimiter,
}
impl gpui_kit::Global for QuickUiGlobal {}
fn with_quick<R>(cx: &mut App, f: impl FnOnce(&mut QuickUiGlobal) -> R) -> R {
    if cx.try_global::<QuickUiGlobal>().is_none() {
        cx.set_global(QuickUiGlobal::default());
    }
    cx.update_global::<QuickUiGlobal, _>(|g, _| f(g))
}

fn open_interactive_dialog(
    ext_id: &str,
    ext_name: &str,
    op: &str,
    payload: &Value,
    reply: oneshot::Sender<Result<Value>>,
    w: &mut Window,
    cx: &mut App,
) {
    let title = match sanitize_clean_text(
        "ui.dialog.title",
        sf(payload, "title").unwrap_or(ext_name),
        120,
        false,
    ) {
        Ok(t) => format!("{ext_name} · {t}"),
        Err(e) => {
            with_quick(cx, |g| g.gate.release(ext_id));
            send_reply(reply, Err(e));
            return;
        }
    };
    let (eid, slot) = (ext_id.to_owned(), Rc::new(RefCell::new(Some(reply))));
    let finish = Rc::new(move |val: Value, cx: &mut App| {
        with_quick(cx, |g| g.gate.release(&eid));
        if let Some(tx) = slot.borrow_mut().take() {
            send_reply(tx, Ok(val));
        }
    });
    if op == "ui.confirm" {
        let body = sanitize_clean_text(
            "ui.confirm.body",
            sf(payload, "body").unwrap_or(""),
            1000,
            true,
        )
        .unwrap_or_default();
        let danger = payload
            .get("danger")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        show_confirm(
            title,
            body,
            danger,
            move |_, cx| finish(json!({ "confirmed": true }), cx),
            w,
            cx,
        );
        return;
    }
    let (inp, opts, width, scroll) = if op == "ui.prompt" {
        let ph = opt_clean("ui.prompt.placeholder", sf(payload, "placeholder"), 120)
            .ok()
            .flatten();
        let init = opt_clean("ui.prompt.initial", sf(payload, "initial"), 1000)
            .ok()
            .flatten();
        let inp = cx.new(|cx| {
            let mut st = InputState::new(w, cx);
            if let Some(p) = ph {
                st = st.placeholder(p);
            }
            if let Some(v) = init {
                st.set_value(v, w, cx);
            }
            st
        });
        (Some(inp), Vec::new(), 32.0, None)
    } else {
        let raw = payload
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|it| ChooseOption {
                id: sf(it, "id").unwrap_or("").to_owned(),
                label: sf(it, "label").unwrap_or("").to_owned(),
                detail: sf(it, "detail").map(str::to_owned),
            })
            .collect();
        match validate_choose_options(raw) {
            Ok(o) => (None, o, 34.0, Some(("ext-choose-scroll".into(), 26.0))),
            Err(e) => {
                finish(json!({ "error": format!("{e:#}") }), cx);
                return;
            }
        }
    };
    let (fc, fb, ff, inp_b) = (Rc::clone(&finish), Rc::clone(&finish), finish, inp.clone());
    open_modal_shell(
        ModalShellSpec {
            title: title.into(),
            width_rems: width,
            scroll,
            on_close: Some(Rc::new(move |_, cx| fc(Value::Null, cx))),
            ..Default::default()
        },
        Rc::new(move |_, cx| {
            if let Some(i) = &inp_b {
                return Input::new(i).into_any_element();
            }
            v_flex()
                .w_full()
                .gap_2()
                .children(opts.iter().enumerate().map(|(i, o)| {
                    let (fin, oid) = (Rc::clone(&fb), o.id.clone());
                    v_flex()
                        .w_full()
                        .gap_0p5()
                        .child(cap_btn(
                            ElementId::Name(format!("ext-choose-opt-{i}").into()),
                            CapsuleBtnVariant::Outline,
                            None,
                            o.label.clone().into(),
                            move |_, w, cx| {
                                fin(json!({ "id": oid }), cx);
                                w.close_dialog(cx);
                            },
                        ))
                        .children(o.detail.as_ref().map(|d| muted_xs(d.clone(), cx)))
                }))
                .into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let mut btns = vec![close_modal_button(
                "ext-quick-cancel",
                t("settings.addons.action.cancel"),
            )];
            if let Some(i) = &inp {
                let (fin, i) = (Rc::clone(&ff), i.clone());
                btns.push(
                    CapsuleBtn::primary("ext-prompt-ok", t("settings.addons.ext.confirm"))
                        .debug("ext-prompt-ok")
                        .on_press(move |_, w, cx| {
                            fin(json!({ "value": i.read(cx).value().to_string() }), cx);
                            w.close_dialog(cx);
                        })
                        .into_any_element(),
                );
            }
            modal_footer(None, btns, cx)
        })),
        w,
        cx,
    );
}

pub(crate) fn dispatch_ui_op(
    ext_id: &str,
    own: &HashSet<String>,
    has_gesture: bool,
    op: &str,
    payload: &Value,
    window: &mut Window,
    cx: &mut App,
) -> Result<Option<Value>> {
    match op {
        "ext.disabled" => {
            with_quick(cx, |g| g.gate.cancel_for_extension(ext_id));
            Ok(None)
        }
        "ui.copy" => {
            let (clean, lbl) = validate_copy_request(
                sf(payload, "text").unwrap_or(""),
                sf(payload, "label"),
                has_gesture,
            )?;
            cx.write_to_clipboard(ClipboardItem::new_string(clean));
            toast::notify_success(
                lbl.map_or_else(
                    || t("settings.addons.ext.copied"),
                    |l| t_args("settings.addons.ext.copied_named", &[("label", &l)]),
                ),
                window,
                cx,
            );
            Ok(Some(Value::Bool(true)))
        }
        "ui.notify" => {
            let p = |k| {
                payload
                    .pointer(k)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            };
            let clean = validate_notify_payload(
                NotifyPayload {
                    title: sf(payload, "title").map(str::to_owned),
                    message: sf(payload, "message").unwrap_or("").to_owned(),
                    system: payload
                        .get("system")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    action_label: p("/action/label"),
                    action_command: p("/action/command"),
                    action_args: payload.pointer("/action/args").cloned(),
                },
                own,
            )?;
            let (now, active) = (Instant::now(), window.is_window_active());
            let ok = with_quick(cx, |g| {
                if clean.system {
                    g.limiter.check_system(ext_id, active, now)
                } else {
                    g.limiter.check_in_app(ext_id, now)
                }
            });
            if ok {
                toast::notify_info(clean.message, window, cx);
            }
            Ok(Some(Value::Bool(ok)))
        }
        "ui.open_surface" => {
            let sid = sf(payload, "surfaceId").unwrap_or("main");
            let frame = parse_surface_frame(ext_id, sid, payload.clone(), &[])?;
            super::surface_bridge::open_surface_modal_for(
                ext_id,
                sid,
                frame,
                HashMap::new(),
                None,
                window,
                cx,
            );
            Ok(Some(Value::Bool(true)))
        }
        "app.open_metadata_editor"
        | "app.open_covers"
        | "app.open_game_settings"
        | "app.fetch_metadata" => {
            ensure!(has_gesture, "{op} requires a live user gesture");
            let gk = sf(payload, "game_key")
                .or_else(|| sf(payload, "key"))
                .context("missing game_key")?;
            let which = match op {
                "app.open_metadata_editor" => "metadata",
                "app.open_covers" => "covers",
                "app.fetch_metadata" => "fetch_metadata",
                _ => "settings",
            };
            run_game_cb(gk, which, window, cx);
            Ok(Some(Value::Bool(true)))
        }
        _ => super::desk_policy::handle_desk_policy(ext_id, op, payload, has_gesture, cx).map(Some),
    }
}

#[cfg(test)]
#[path = "quick_dialogs_tests.rs"]
mod tests;
