//! Quick extension dialogs (`ui.confirm`, `ui.prompt`, `ui.choose`), guarded
//! clipboard copy (`ui.copy`), and rate-limited notifications (`ui.notify`).
//!
//! Enforces strict safety & UX bounds:
//! - At most 1 open question dialog per extension at a time; auto-closes on
//!   extension disable/unload; user decision time is excluded from JS timeout.
//! - `ui.choose` accepts 1..=50 validated items with clean non-bidi text.
//! - `ui.copy` requires a live user gesture, caps payload at 100,000 chars,
//!   and caps optional toast label at 40 chars.
//! - `ui.notify` enforces a per-extension token bucket (burst 5, 0.5/s),
//!   throttles system/OS notifications to 1/30s only when unfocused, and
//!   restricts `action.command` to the extension's own declared commands.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail, ensure};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    WindowExt as _,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, BorrowAppContext as _, ClipboardItem, ElementId, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window,
};
use irori_core::cmd_spec::CancellationToken;
use irori_extensions::ui_slot::surface::sanitize_clean_text;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ConfirmModalSpec, ModalShellSpec, close_modal_button,
    modal_footer, muted_xs, open_confirm_modal, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::toast;

pub const MAX_COPY_CHARS: usize = 100_000;
pub const MAX_LABEL_CHARS: usize = 40;
pub const MAX_CHOOSE_ITEMS: usize = 50;
pub const MAX_NOTIFY_BODY_CHARS: usize = 500;
pub const MAX_ACTION_ARGS_BYTES: usize = 2 * 1024;

/// Validated choice entry for `ui.choose`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChooseOption {
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
}

/// Validated `ui.notify` payload ready for toast / unfocused system delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotifyPayload {
    pub title: Option<String>,
    pub message: String,
    pub system: bool,
    pub action_label: Option<String>,
    pub action_command: Option<String>,
    pub action_args: Option<serde_json::Value>,
}

/// Per-extension gate guaranteeing at most one open interactive question
/// (`confirm` / `prompt` / `choose`) and clean cancellation on disable.
#[derive(Default)]
pub(crate) struct QuickDialogGate {
    open: HashMap<String, CancellationToken>,
}

impl QuickDialogGate {
    pub fn acquire(&mut self, ext_id: &str) -> Result<CancellationToken> {
        if self.open.contains_key(ext_id) {
            bail!("extension `{ext_id}` already has an open dialog");
        }
        let token = CancellationToken::new();
        self.open.insert(ext_id.to_owned(), token.clone());
        Ok(token)
    }

    pub fn release(&mut self, ext_id: &str) {
        self.open.remove(ext_id);
    }

    /// Auto-close and cancel any open question owned by `ext_id` (e.g. on disable).
    pub fn cancel_for_extension(&mut self, ext_id: &str) {
        if let Some(tok) = self.open.remove(ext_id) {
            tok.cancel();
        }
    }

    pub fn is_open(&self, ext_id: &str) -> bool {
        self.open.contains_key(ext_id)
    }
}

/// Per-extension token bucket for `ui.notify`: burst 5, 0.5/s steady rate, and
/// at most 1 OS/system notification every 30s (only when the app is unfocused).
#[derive(Default)]
pub(crate) struct NotifyLimiter {
    buckets: HashMap<String, Bucket>,
}

struct Bucket {
    tokens: f64,
    last_refill: Instant,
    last_system: Option<Instant>,
}

impl NotifyLimiter {
    pub fn check_in_app(&mut self, ext_id: &str, now: Instant) -> bool {
        let b = self.buckets.entry(ext_id.to_owned()).or_insert(Bucket {
            tokens: 5.0,
            last_refill: now,
            last_system: None,
        });
        let elapsed = now.saturating_duration_since(b.last_refill).as_secs_f64();
        b.tokens = (b.tokens + elapsed * 0.5).min(5.0);
        b.last_refill = now;
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn check_system(&mut self, ext_id: &str, window_focused: bool, now: Instant) -> bool {
        if window_focused {
            return false;
        }
        let b = self.buckets.entry(ext_id.to_owned()).or_insert(Bucket {
            tokens: 5.0,
            last_refill: now,
            last_system: None,
        });
        if b.last_system
            .is_some_and(|prev| now.saturating_duration_since(prev) < Duration::from_secs(30))
        {
            return false;
        }
        b.last_system = Some(now);
        true
    }
}

/// Validate a `ui.copy` request before writing to the system clipboard.
pub(crate) fn validate_copy_request(
    text: &str,
    label: Option<&str>,
    has_gesture: bool,
) -> Result<(String, Option<String>)> {
    ensure!(has_gesture, "ui.copy requires a live user gesture");
    let clean_text = sanitize_clean_text("ui.copy.text", text, MAX_COPY_CHARS, true)?;
    let clean_label = match label {
        Some(l) if !l.trim().is_empty() => Some(sanitize_clean_text(
            "ui.copy.label",
            l.trim(),
            MAX_LABEL_CHARS,
            false,
        )?),
        _ => None,
    };
    Ok((clean_text, clean_label))
}

/// Execute a validated `ui.copy` request on the UI thread with toast feedback.
pub(crate) fn run_ext_copy(
    text: &str,
    label: Option<&str>,
    has_gesture: bool,
    window: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let (clean_text, clean_label) = validate_copy_request(text, label, has_gesture)?;
    cx.write_to_clipboard(ClipboardItem::new_string(clean_text));
    let notice = match clean_label {
        Some(lbl) => t_args("settings.addons.ext.copied_named", &[("label", &lbl)]),
        None => t("settings.addons.ext.copied"),
    };
    toast::notify_success(notice, window, cx);
    Ok(())
}

/// Validate `ui.choose` options (1..=50 unique non-empty ids, clean text).
pub(crate) fn validate_choose_options(raw: Vec<ChooseOption>) -> Result<Vec<ChooseOption>> {
    ensure!(
        !raw.is_empty() && raw.len() <= MAX_CHOOSE_ITEMS,
        "ui.choose requires 1..={MAX_CHOOSE_ITEMS} items"
    );
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for opt in raw {
        let id = sanitize_clean_text("ui.choose.id", opt.id.trim(), 128, false)?;
        ensure!(
            !id.is_empty() && seen.insert(id.clone()),
            "duplicate or empty choose id"
        );
        let label = sanitize_clean_text("ui.choose.label", opt.label.trim(), 120, false)?;
        ensure!(!label.is_empty(), "choose label must not be empty");
        let detail = opt
            .detail
            .as_deref()
            .filter(|d| !d.trim().is_empty())
            .map(|d| sanitize_clean_text("ui.choose.detail", d.trim(), 240, false))
            .transpose()?;
        out.push(ChooseOption { id, label, detail });
    }
    Ok(out)
}

/// Validate a `ui.notify` payload against text bounds and the extension's own
/// `contributes.commands` allowlist.
pub(crate) fn validate_notify_payload(
    raw: NotifyPayload,
    own_commands: &HashSet<String>,
) -> Result<NotifyPayload> {
    let title = raw
        .title
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| sanitize_clean_text("ui.notify.title", s.trim(), 120, false))
        .transpose()?;
    let message = sanitize_clean_text(
        "ui.notify.message",
        &raw.message,
        MAX_NOTIFY_BODY_CHARS,
        true,
    )?;
    ensure!(
        !message.trim().is_empty(),
        "ui.notify message must not be empty"
    );
    let action_label = raw
        .action_label
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| sanitize_clean_text("ui.notify.action.label", s.trim(), MAX_LABEL_CHARS, false))
        .transpose()?;
    if let Some(cmd) = &raw.action_command {
        ensure!(
            own_commands.contains(cmd),
            "ui.notify action.command `{cmd}` is not in contributes.commands"
        );
    }
    if let Some(args) = &raw.action_args {
        let len = serde_json::to_vec(args)?.len();
        ensure!(
            len <= MAX_ACTION_ARGS_BYTES,
            "ui.notify action.args exceeds 2 KiB"
        );
    }
    Ok(NotifyPayload {
        title,
        message,
        system: raw.system,
        action_label,
        action_command: raw.action_command,
        action_args: raw.action_args,
    })
}

/// Callback invoked with the user's boolean answer from `ui.confirm`.
pub(crate) type ConfirmCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Callback invoked with the user's selected/entered string from `ui.prompt` or `ui.choose`.
pub(crate) type PromptCallback = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

/// Open a native `ui.confirm` dialog resolving to `true` (confirmed) or `false`.
pub(crate) fn open_ext_confirm(
    ext_name: &str,
    title: &str,
    body: &str,
    danger: bool,
    on_result: ConfirmCallback,
    window: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let title = sanitize_clean_text("ui.confirm.title", title, 120, false)?;
    let body = sanitize_clean_text("ui.confirm.body", body, 1000, true)?;
    let heading = format!("{ext_name} · {title}");
    let spec = ConfirmModalSpec::new(
        "ext-quick-confirm",
        if danger {
            IconName::TriangleAlert
        } else {
            IconName::CircleQuestionMark
        },
        heading.into(),
        body.into(),
        t("settings.addons.action.cancel"),
        t("settings.addons.ext.confirm"),
    )
    .danger(danger);
    open_confirm_modal(
        spec,
        Rc::new(move |w, cx| on_result(true, w, cx)),
        window,
        cx,
    );
    Ok(())
}

/// Open a native `ui.prompt` modal returning `Some(text)` or `None` on cancel.
pub(crate) fn open_ext_prompt(
    ext_name: &str,
    title: &str,
    placeholder: Option<&str>,
    initial: Option<&str>,
    on_result: PromptCallback,
    window: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let title = sanitize_clean_text("ui.prompt.title", title, 120, false)?;
    let ph = placeholder
        .map(|s| sanitize_clean_text("ui.prompt.placeholder", s, 120, false))
        .transpose()?;
    let init = initial
        .map(|s| sanitize_clean_text("ui.prompt.initial", s, 1000, false))
        .transpose()?;
    let input = cx.new(|cx| {
        let mut st = InputState::new(window, cx);
        if let Some(p) = ph {
            st = st.placeholder(p);
        }
        if let Some(v) = init {
            st.set_value(v, window, cx);
        }
        st
    });
    let submitted = Rc::new(std::cell::Cell::new(false));
    let sub_close = Rc::clone(&submitted);
    let cancel_cb = Rc::clone(&on_result);
    let body_input = input.clone();
    let ok_input = input;
    open_modal_shell(
        ModalShellSpec {
            title: format!("{ext_name} · {title}").into(),
            width_rems: 32.0,
            on_close: Some(Rc::new(move |w, cx| {
                if !sub_close.get() {
                    cancel_cb(None, w, cx);
                }
            })),
            ..Default::default()
        },
        Rc::new(move |_, _| Input::new(&body_input).into_any_element()),
        Some(Rc::new(move |_, cx| {
            let ok_cb = Rc::clone(&on_result);
            let flag = Rc::clone(&submitted);
            let inp = ok_input.clone();
            modal_footer(
                None,
                vec![
                    close_modal_button("ext-prompt-cancel", t("settings.addons.action.cancel")),
                    CapsuleBtn::primary("ext-prompt-ok", t("settings.addons.ext.confirm"))
                        .debug("ext-prompt-ok")
                        .on_press(move |_, w, cx| {
                            flag.set(true);
                            let val = inp.read(cx).value().to_string();
                            w.close_dialog(cx);
                            ok_cb(Some(val), w, cx);
                        })
                        .into_any_element(),
                ],
                cx,
            )
        })),
        window,
        cx,
    );
    Ok(())
}

/// Open a native `ui.choose` option picker returning `Some(option_id)` or `None`.
pub(crate) fn open_ext_choose(
    ext_name: &str,
    title: &str,
    options: Vec<ChooseOption>,
    on_result: PromptCallback,
    window: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let title = sanitize_clean_text("ui.choose.title", title, 120, false)?;
    let validated = validate_choose_options(options)?;
    let picked = Rc::new(std::cell::Cell::new(false));
    let picked_close = Rc::clone(&picked);
    let cancel_cb = Rc::clone(&on_result);
    open_modal_shell(
        ModalShellSpec {
            title: format!("{ext_name} · {title}").into(),
            width_rems: 34.0,
            scroll: Some(("ext-choose-scroll".into(), 26.0)),
            on_close: Some(Rc::new(move |w, cx| {
                if !picked_close.get() {
                    cancel_cb(None, w, cx);
                }
            })),
            ..Default::default()
        },
        Rc::new(move |_, cx| {
            v_flex()
                .w_full()
                .gap_2()
                .children(validated.iter().enumerate().map(|(i, opt)| {
                    let id = opt.id.clone();
                    let cb = Rc::clone(&on_result);
                    let flag = Rc::clone(&picked);
                    let btn = CapsuleBtn::new(
                        ElementId::Name(SharedString::from(format!("ext-choose-opt-{i}"))),
                        irori_ui::components::CapsuleBtnVariant::Outline,
                    )
                    .on_press(move |_, w, cx| {
                        flag.set(true);
                        w.close_dialog(cx);
                        cb(Some(id.clone()), w, cx);
                    });
                    let mut btn = btn;
                    btn.label = Some(opt.label.clone().into());
                    v_flex()
                        .w_full()
                        .gap_0p5()
                        .child(btn)
                        .children(opt.detail.as_ref().map(|d| muted_xs(d.clone(), cx)))
                }))
                .into_any_element()
        }),
        Some(Rc::new(|_, cx| {
            modal_footer(
                None,
                vec![close_modal_button(
                    "ext-choose-cancel",
                    t("settings.addons.action.cancel"),
                )],
                cx,
            )
        })),
        window,
        cx,
    );
    Ok(())
}

#[derive(Default)]
struct QuickDialogGateGlobal(QuickDialogGate);
impl gpui_kit::Global for QuickDialogGateGlobal {}

#[derive(Default)]
struct NotifyLimiterGlobal(NotifyLimiter);
impl gpui_kit::Global for NotifyLimiterGlobal {}

pub(crate) struct UiOpCtx<'a> {
    pub(crate) ext_id: &'a str,
    pub(crate) ext_name: &'a str,
    pub(crate) own_commands: &'a HashSet<String>,
    pub(crate) has_gesture: bool,
}

/// Unified UI-thread dispatcher for extension dialogs, clipboard copy,
/// rate-limited notifications, declarative surfaces, and desktop policy checks.
pub(crate) fn dispatch_ui_op(
    ctx: &UiOpCtx<'_>,
    op: &str,
    payload: &serde_json::Value,
    window: &mut Window,
    cx: &mut App,
) -> Result<Option<serde_json::Value>> {
    let (ext_id, ext_name, own_commands, has_gesture) =
        (ctx.ext_id, ctx.ext_name, ctx.own_commands, ctx.has_gesture);
    if cx.try_global::<QuickDialogGateGlobal>().is_none() {
        cx.set_global(QuickDialogGateGlobal::default());
    }
    if cx.try_global::<NotifyLimiterGlobal>().is_none() {
        cx.set_global(NotifyLimiterGlobal::default());
    }
    match op {
        "ext.disabled" => {
            cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.cancel_for_extension(ext_id));
            Ok(None)
        }
        "ui.copy" => {
            let text = payload.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let label = payload.get("label").and_then(|v| v.as_str());
            run_ext_copy(text, label, has_gesture, window, cx)?;
            Ok(Some(serde_json::Value::Bool(true)))
        }
        "ui.notify" => {
            let raw = NotifyPayload {
                title: payload
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
                message: payload
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned(),
                system: payload
                    .get("system")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                action_label: payload
                    .pointer("/action/label")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
                action_command: payload
                    .pointer("/action/command")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
                action_args: payload.pointer("/action/args").cloned(),
            };
            let clean = validate_notify_payload(raw, own_commands)?;
            let now = Instant::now();
            let allowed = cx.update_global::<NotifyLimiterGlobal, _>(|l, _| {
                if clean.system {
                    l.0.check_system(ext_id, window.is_window_active(), now)
                } else {
                    l.0.check_in_app(ext_id, now)
                }
            });
            if allowed {
                toast::notify_info(clean.message, window, cx);
            }
            Ok(Some(serde_json::Value::Bool(allowed)))
        }
        "ui.confirm" | "ui.prompt" | "ui.choose" => {
            let busy = cx.global::<QuickDialogGateGlobal>().0.is_open(ext_id);
            ensure!(!busy, "extension `{ext_id}` already has an open dialog");
            let _tok = cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.acquire(ext_id))?;
            let eid = ext_id.to_owned();
            let title = payload
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or(ext_name);
            let res = match op {
                "ui.confirm" => open_ext_confirm(
                    ext_name,
                    title,
                    payload.get("body").and_then(|v| v.as_str()).unwrap_or(""),
                    payload
                        .get("danger")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    Rc::new(move |_, _, cx| {
                        cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.release(&eid));
                    }),
                    window,
                    cx,
                ),
                "ui.prompt" => open_ext_prompt(
                    ext_name,
                    title,
                    payload.get("placeholder").and_then(|v| v.as_str()),
                    payload.get("initial").and_then(|v| v.as_str()),
                    Rc::new(move |_, _, cx| {
                        cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.release(&eid));
                    }),
                    window,
                    cx,
                ),
                _ => {
                    let opts: Vec<ChooseOption> = payload
                        .get("items")
                        .and_then(|v| v.as_array())
                        .into_iter()
                        .flatten()
                        .map(|it| ChooseOption {
                            id: it
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_owned(),
                            label: it
                                .get("label")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_owned(),
                            detail: it.get("detail").and_then(|v| v.as_str()).map(str::to_owned),
                        })
                        .collect();
                    open_ext_choose(
                        ext_name,
                        title,
                        opts,
                        Rc::new(move |_, _, cx| {
                            cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.release(&eid));
                        }),
                        window,
                        cx,
                    )
                }
            };
            if res.is_err() {
                cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.release(ext_id));
            }
            res?;
            Ok(Some(serde_json::Value::Bool(true)))
        }
        "ui.open_surface" => {
            let sid = payload
                .get("surfaceId")
                .and_then(|v| v.as_str())
                .unwrap_or("main");
            let frame = irori_extensions::ui_slot::surface::parse_surface_frame(
                ext_id,
                sid,
                payload.clone(),
                &[],
            )?;
            let next = frame.clone();
            let view =
                super::surface_bridge::open_surface_modal(frame, HashMap::new(), None, window, cx);
            let effects_count = view.read(cx).pending_effects().len();
            if effects_count > 0 {
                view.update(cx, |v, cx| v.update_frame(next, cx));
            }
            Ok(Some(serde_json::Value::Bool(true)))
        }
        "desk.register_keys" => {
            super::desk_keys::sync_declarative_bindings(Vec::new(), cx);
            Ok(None)
        }
        "desk.set_search_providers" => {
            super::search_bridge::set_search_providers(Vec::new(), cx);
            Ok(None)
        }
        _ => super::desk_policy::handle_desk_policy(ext_id, op, payload, cx).map(Some),
    }
}

#[cfg(test)]
#[path = "quick_dialogs_tests.rs"]
mod tests;
