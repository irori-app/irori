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
    AnyElement, App, AppContext as _, BorrowAppContext as _, ClipboardItem, ElementId, IntoElement,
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
pub(crate) struct QuickDialogGate(HashMap<String, CancellationToken>);

impl QuickDialogGate {
    pub fn acquire(&mut self, ext_id: &str) -> Result<CancellationToken> {
        if self.0.contains_key(ext_id) {
            bail!("extension `{ext_id}` already has an open dialog");
        }
        let tok = CancellationToken::new();
        self.0.insert(ext_id.to_owned(), tok.clone());
        Ok(tok)
    }
    pub fn release(&mut self, ext_id: &str) {
        self.0.remove(ext_id);
    }
    pub fn cancel_for_extension(&mut self, ext_id: &str) {
        if let Some(tok) = self.0.remove(ext_id) {
            tok.cancel();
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
        let (tokens, last, _) = self.0.entry(ext_id.to_owned()).or_insert((5.0, now, None));
        *tokens = (*tokens + now.saturating_duration_since(*last).as_secs_f64() * 0.5).min(5.0);
        *last = now;
        let ok = *tokens >= 1.0;
        if ok {
            *tokens -= 1.0;
        }
        ok
    }
    pub fn check_system(&mut self, ext_id: &str, window_focused: bool, now: Instant) -> bool {
        if window_focused {
            return false;
        }
        let (_, _, last_sys) = self.0.entry(ext_id.to_owned()).or_insert((5.0, now, None));
        if last_sys.is_some_and(|p| now.saturating_duration_since(p) < Duration::from_secs(30)) {
            return false;
        }
        *last_sys = Some(now);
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
    own_commands: &HashSet<String>,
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
    ensure!(
        !message.trim().is_empty()
            && raw
                .action_command
                .as_ref()
                .is_none_or(|c| own_commands.contains(c))
            && raw.action_args.as_ref().is_none_or(
                |a| serde_json::to_vec(a).is_ok_and(|b| b.len() <= MAX_ACTION_ARGS_BYTES)
            ),
        "invalid ui.notify payload"
    );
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

pub(crate) struct UiOpCtx<'a> {
    pub(crate) ext_id: &'a str,
    pub(crate) ext_name: &'a str,
    pub(crate) own_commands: &'a HashSet<String>,
    pub(crate) has_gesture: bool,
}

fn render_quick_body(
    op: &str,
    done: Rc<Cell<bool>>,
    rel: Rc<dyn Fn(&mut App)>,
    inp: Option<gpui_kit::Entity<InputState>>,
    opts: &[ChooseOption],
    cx: &mut App,
) -> AnyElement {
    if op == "ui.prompt"
        && let Some(inp) = inp
    {
        return Input::new(&inp).into_any_element();
    }
    v_flex()
        .w_full()
        .gap_2()
        .children(opts.iter().enumerate().map(|(i, o)| {
            let (fl, r) = (Rc::clone(&done), Rc::clone(&rel));
            v_flex()
                .w_full()
                .gap_0p5()
                .child(cap_btn(
                    ElementId::Name(format!("ext-choose-opt-{i}").into()),
                    CapsuleBtnVariant::Outline,
                    None,
                    o.label.clone().into(),
                    move |_, w, cx| {
                        fl.set(true);
                        w.close_dialog(cx);
                        r(cx);
                    },
                ))
                .children(o.detail.as_ref().map(|d| muted_xs(d.clone(), cx)))
        }))
        .into_any_element()
}

fn open_quick_dialog(
    ext_id: &str,
    ext_name: &str,
    op: &str,
    payload: &Value,
    w: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let title = sanitize_clean_text(
        "ui.dialog.title",
        sf(payload, "title").unwrap_or(ext_name),
        120,
        false,
    )?;
    let full_title: SharedString = format!("{ext_name} · {title}").into();
    let eid = ext_id.to_owned();
    if op == "ui.confirm" {
        let body = sanitize_clean_text(
            "ui.confirm.body",
            sf(payload, "body").unwrap_or(""),
            1000,
            true,
        )?;
        let danger = payload
            .get("danger")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let spec = ConfirmModalSpec::new(
            "ext-quick-confirm",
            if danger {
                IconName::TriangleAlert
            } else {
                IconName::CircleQuestionMark
            },
            full_title,
            body.into(),
            t("settings.addons.action.cancel"),
            t("settings.addons.ext.confirm"),
        )
        .danger(danger);
        open_confirm_modal(
            spec,
            Rc::new(move |_, cx| with_quick(cx, |g| g.gate.release(&eid))),
            w,
            cx,
        );
        return Ok(());
    }
    let (inp, opts, width, scroll) = if op == "ui.prompt" {
        let ph = opt_clean("ui.prompt.placeholder", sf(payload, "placeholder"), 120)?;
        let init = opt_clean("ui.prompt.initial", sf(payload, "initial"), 1000)?;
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
        let items = payload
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
        (
            None,
            validate_choose_options(items)?,
            34.0,
            Some(("ext-choose-scroll".into(), 26.0)),
        )
    };
    let done = Rc::new(Cell::new(false));
    let rel: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| with_quick(cx, |g| g.gate.release(&eid)));
    let (dc, rc, db, rb, op_owned, inp_b, inp_f) = (
        Rc::clone(&done),
        Rc::clone(&rel),
        Rc::clone(&done),
        Rc::clone(&rel),
        op.to_owned(),
        inp.clone(),
        inp,
    );
    open_modal_shell(
        ModalShellSpec {
            title: full_title,
            width_rems: width,
            scroll,
            on_close: Some(Rc::new(move |_, cx| {
                if !dc.get() {
                    rc(cx);
                }
            })),
            ..Default::default()
        },
        Rc::new(move |_, cx| {
            render_quick_body(
                &op_owned,
                Rc::clone(&db),
                Rc::clone(&rb),
                inp_b.clone(),
                &opts,
                cx,
            )
        }),
        Some(Rc::new(move |_, cx| {
            let mut btns = vec![close_modal_button(
                "ext-quick-cancel",
                t("settings.addons.action.cancel"),
            )];
            if let Some(i) = &inp_f {
                let (fl, r, i) = (Rc::clone(&done), Rc::clone(&rel), i.clone());
                btns.push(
                    CapsuleBtn::primary("ext-prompt-ok", t("settings.addons.ext.confirm"))
                        .debug("ext-prompt-ok")
                        .on_press(move |_, w, cx| {
                            fl.set(true);
                            tracing::debug!(
                                len = i.read(cx).value().len(),
                                "extension prompt submitted"
                            );
                            w.close_dialog(cx);
                            r(cx);
                        })
                        .into_any_element(),
                );
            }
            modal_footer(None, btns, cx)
        })),
        w,
        cx,
    );
    Ok(())
}

pub(crate) fn dispatch_ui_op(
    ctx: &UiOpCtx<'_>,
    op: &str,
    payload: &Value,
    window: &mut Window,
    cx: &mut App,
) -> Result<Option<Value>> {
    let (ext_id, ext_name) = (ctx.ext_id, ctx.ext_name);
    match op {
        "ext.disabled" => {
            with_quick(cx, |g| g.gate.cancel_for_extension(ext_id));
            Ok(None)
        }
        "ui.copy" => {
            let (clean, lbl) = validate_copy_request(
                sf(payload, "text").unwrap_or(""),
                sf(payload, "label"),
                ctx.has_gesture,
            )?;
            cx.write_to_clipboard(ClipboardItem::new_string(clean));
            toast::notify_success(
                match lbl {
                    Some(l) => t_args("settings.addons.ext.copied_named", &[("label", &l)]),
                    None => t("settings.addons.ext.copied"),
                },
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
                ctx.own_commands,
            )?;
            let now = Instant::now();
            let active = window.is_window_active();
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
        "ui.confirm" | "ui.prompt" | "ui.choose" => {
            let _tok = with_quick(cx, |g| g.gate.acquire(ext_id))?;
            let res = open_quick_dialog(ext_id, ext_name, op, payload, window, cx);
            if res.is_err() {
                with_quick(cx, |g| g.gate.release(ext_id));
            }
            res?;
            Ok(Some(Value::Bool(true)))
        }
        "ui.open_surface" => {
            let frame = parse_surface_frame(
                ext_id,
                sf(payload, "surfaceId").unwrap_or("main"),
                payload.clone(),
                &[],
            )?;
            super::surface_bridge::open_surface_modal(frame, HashMap::new(), None, window, cx);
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
