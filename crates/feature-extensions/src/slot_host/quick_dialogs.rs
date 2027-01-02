//! Quick extension dialogs (`ui.confirm`, `ui.prompt`, `ui.choose`), guarded
//! clipboard copy (`ui.copy`), and rate-limited notifications (`ui.notify`).

use std::cell::Cell;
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
use irori_extensions::ui_slot::surface::{parse_surface_frame, sanitize_clean_text};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ConfirmModalSpec, ModalShellSpec, close_modal_button,
    modal_footer, muted_xs, open_confirm_modal, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::toast;
use serde_json::Value;

pub const MAX_COPY_CHARS: usize = 100_000;
pub const MAX_LABEL_CHARS: usize = 40;
pub const MAX_CHOOSE_ITEMS: usize = 50;
pub const MAX_NOTIFY_BODY_CHARS: usize = 500;
pub const MAX_ACTION_ARGS_BYTES: usize = 2 * 1024;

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
pub(crate) struct QuickDialogGate {
    open: HashMap<String, CancellationToken>,
}

impl QuickDialogGate {
    pub fn acquire(&mut self, ext_id: &str) -> Result<CancellationToken> {
        if self.open.contains_key(ext_id) {
            bail!("extension `{ext_id}` already has an open dialog");
        }
        let tok = CancellationToken::new();
        self.open.insert(ext_id.to_owned(), tok.clone());
        Ok(tok)
    }

    pub fn release(&mut self, ext_id: &str) {
        self.open.remove(ext_id);
    }

    pub fn cancel_for_extension(&mut self, ext_id: &str) {
        if let Some(tok) = self.open.remove(ext_id) {
            tok.cancel();
        }
    }

    pub fn is_open(&self, ext_id: &str) -> bool {
        self.open.contains_key(ext_id)
    }
}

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
    fn bucket(&mut self, ext_id: &str, now: Instant) -> &mut Bucket {
        self.buckets.entry(ext_id.to_owned()).or_insert(Bucket {
            tokens: 5.0,
            last_refill: now,
            last_system: None,
        })
    }

    pub fn check_in_app(&mut self, ext_id: &str, now: Instant) -> bool {
        let b = self.bucket(ext_id, now);
        b.tokens =
            (b.tokens + now.saturating_duration_since(b.last_refill).as_secs_f64() * 0.5).min(5.0);
        b.last_refill = now;
        let ok = b.tokens >= 1.0;
        if ok {
            b.tokens -= 1.0;
        }
        ok
    }

    pub fn check_system(&mut self, ext_id: &str, window_focused: bool, now: Instant) -> bool {
        if window_focused {
            return false;
        }
        let b = self.bucket(ext_id, now);
        if b.last_system
            .is_some_and(|p| now.saturating_duration_since(p) < Duration::from_secs(30))
        {
            return false;
        }
        b.last_system = Some(now);
        true
    }
}

fn opt_clean(field: &str, raw: Option<&str>, max: usize) -> Result<Option<String>> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| sanitize_clean_text(field, s, max, false))
        .transpose()
}

pub(crate) fn validate_copy_request(
    text: &str,
    label: Option<&str>,
    has_gesture: bool,
) -> Result<(String, Option<String>)> {
    ensure!(has_gesture, "ui.copy requires a live user gesture");
    let clean = sanitize_clean_text("ui.copy.text", text, MAX_COPY_CHARS, true)?;
    Ok((clean, opt_clean("ui.copy.label", label, MAX_LABEL_CHARS)?))
}

pub(crate) fn run_ext_copy(
    text: &str,
    label: Option<&str>,
    has_gesture: bool,
    window: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let (clean, lbl) = validate_copy_request(text, label, has_gesture)?;
    cx.write_to_clipboard(ClipboardItem::new_string(clean));
    let notice = match lbl {
        Some(l) => t_args("settings.addons.ext.copied_named", &[("label", &l)]),
        None => t("settings.addons.ext.copied"),
    };
    toast::notify_success(notice, window, cx);
    Ok(())
}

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
        let detail = opt_clean("ui.choose.detail", opt.detail.as_deref(), 240)?;
        out.push(ChooseOption { id, label, detail });
    }
    Ok(out)
}

pub(crate) fn validate_notify_payload(
    raw: NotifyPayload,
    own_commands: &HashSet<String>,
) -> Result<NotifyPayload> {
    let title = opt_clean("ui.notify.title", raw.title.as_deref(), 120)?;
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
    let action_label = opt_clean(
        "ui.notify.action.label",
        raw.action_label.as_deref(),
        MAX_LABEL_CHARS,
    )?;
    if let Some(cmd) = &raw.action_command {
        ensure!(
            own_commands.contains(cmd),
            "ui.notify action.command `{cmd}` is not in contributes.commands"
        );
    }
    if let Some(args) = &raw.action_args {
        ensure!(
            serde_json::to_vec(args)?.len() <= MAX_ACTION_ARGS_BYTES,
            "ui.notify action.args exceeds 2 KiB"
        );
    }
    Ok(NotifyPayload {
        title,
        message,
        action_label,
        ..raw
    })
}

pub(crate) type ConfirmCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub(crate) type PromptCallback = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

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
    let icon = if danger {
        IconName::TriangleAlert
    } else {
        IconName::CircleQuestionMark
    };
    let spec = ConfirmModalSpec::new(
        "ext-quick-confirm",
        icon,
        format!("{ext_name} · {title}").into(),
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
    let (ph, init) = (
        opt_clean("ui.prompt.placeholder", placeholder, 120)?,
        opt_clean("ui.prompt.initial", initial, 1000)?,
    );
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
    let done = Rc::new(Cell::new(false));
    let (done_c, cancel_cb, body_in, ok_in) = (
        Rc::clone(&done),
        Rc::clone(&on_result),
        input.clone(),
        input,
    );
    open_modal_shell(
        ModalShellSpec {
            title: format!("{ext_name} · {title}").into(),
            width_rems: 32.0,
            on_close: Some(Rc::new(move |w, cx| {
                if !done_c.get() {
                    cancel_cb(None, w, cx);
                }
            })),
            ..Default::default()
        },
        Rc::new(move |_, _| Input::new(&body_in).into_any_element()),
        Some(Rc::new(move |_, cx| {
            let (ok_cb, flag, inp) = (Rc::clone(&on_result), Rc::clone(&done), ok_in.clone());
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
    let done = Rc::new(Cell::new(false));
    let (done_c, cancel_cb) = (Rc::clone(&done), Rc::clone(&on_result));
    open_modal_shell(
        ModalShellSpec {
            title: format!("{ext_name} · {title}").into(),
            width_rems: 34.0,
            scroll: Some(("ext-choose-scroll".into(), 26.0)),
            on_close: Some(Rc::new(move |w, cx| {
                if !done_c.get() {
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
                    let (id, cb, flag) = (opt.id.clone(), Rc::clone(&on_result), Rc::clone(&done));
                    let btn = cap_btn(
                        ElementId::Name(SharedString::from(format!("ext-choose-opt-{i}"))),
                        CapsuleBtnVariant::Outline,
                        None,
                        opt.label.clone().into(),
                        move |_, w, cx| {
                            flag.set(true);
                            w.close_dialog(cx);
                            cb(Some(id.clone()), w, cx);
                        },
                    );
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

fn sfield<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

pub(crate) fn dispatch_ui_op(
    ctx: &UiOpCtx<'_>,
    op: &str,
    payload: &Value,
    window: &mut Window,
    cx: &mut App,
) -> Result<Option<Value>> {
    if cx.try_global::<QuickDialogGateGlobal>().is_none() {
        cx.set_global(QuickDialogGateGlobal::default());
    }
    if cx.try_global::<NotifyLimiterGlobal>().is_none() {
        cx.set_global(NotifyLimiterGlobal::default());
    }
    let (ext_id, ext_name) = (ctx.ext_id, ctx.ext_name);
    match op {
        "ext.disabled" => {
            cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.cancel_for_extension(ext_id));
            Ok(None)
        }
        "ui.copy" => {
            run_ext_copy(
                sfield(payload, "text").unwrap_or(""),
                sfield(payload, "label"),
                ctx.has_gesture,
                window,
                cx,
            )?;
            Ok(Some(Value::Bool(true)))
        }
        "ui.notify" => {
            let clean = validate_notify_payload(
                NotifyPayload {
                    title: sfield(payload, "title").map(str::to_owned),
                    message: sfield(payload, "message").unwrap_or("").to_owned(),
                    system: payload
                        .get("system")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    action_label: payload
                        .pointer("/action/label")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    action_command: payload
                        .pointer("/action/command")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    action_args: payload.pointer("/action/args").cloned(),
                },
                ctx.own_commands,
            )?;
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
            Ok(Some(Value::Bool(allowed)))
        }
        "ui.confirm" | "ui.prompt" | "ui.choose" => {
            ensure!(
                !cx.global::<QuickDialogGateGlobal>().0.is_open(ext_id),
                "extension `{ext_id}` already has an open dialog"
            );
            let _tok = cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.acquire(ext_id))?;
            let title = sfield(payload, "title").unwrap_or(ext_name);
            let eid = ext_id.to_owned();
            let rel_p: PromptCallback = Rc::new(move |_, _, cx| {
                cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.release(&eid))
            });
            let eid_c = ext_id.to_owned();
            let res = match op {
                "ui.confirm" => open_ext_confirm(
                    ext_name,
                    title,
                    sfield(payload, "body").unwrap_or(""),
                    payload
                        .get("danger")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    Rc::new(move |_, _, cx| {
                        cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.release(&eid_c))
                    }),
                    window,
                    cx,
                ),
                "ui.prompt" => open_ext_prompt(
                    ext_name,
                    title,
                    sfield(payload, "placeholder"),
                    sfield(payload, "initial"),
                    rel_p,
                    window,
                    cx,
                ),
                _ => {
                    let opts = payload
                        .get("items")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|it| ChooseOption {
                            id: sfield(it, "id").unwrap_or("").to_owned(),
                            label: sfield(it, "label").unwrap_or("").to_owned(),
                            detail: sfield(it, "detail").map(str::to_owned),
                        })
                        .collect();
                    open_ext_choose(ext_name, title, opts, rel_p, window, cx)
                }
            };
            if res.is_err() {
                cx.update_global::<QuickDialogGateGlobal, _>(|g, _| g.0.release(ext_id));
            }
            res?;
            Ok(Some(Value::Bool(true)))
        }
        "ui.open_surface" => {
            let sid = sfield(payload, "surfaceId").unwrap_or("main");
            let frame = parse_surface_frame(ext_id, sid, payload.clone(), &[])?;
            let next = frame.clone();
            let view =
                super::surface_bridge::open_surface_modal(frame, HashMap::new(), None, window, cx);
            if !view.read(cx).pending_effects().is_empty() {
                view.update(cx, |v, cx| v.update_frame(next, cx));
            }
            Ok(Some(Value::Bool(true)))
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
