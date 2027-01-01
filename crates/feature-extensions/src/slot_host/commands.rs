//! Native controls for cached sidebar pages. Palette queries never start a worker.
use super::*;
use gpui_kit::component::{
    WindowExt as _,
    input::{Input, InputState},
};
use irori_extensions::CallCancelledError;
use irori_extensions::ui_slot_runner::invoke_slot_action;
use irori_ui::components::ext_slot::{apply_ext_slot_feedback, restore_ext_slot_focus};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, modal_footer, open_modal_shell,
};
use irori_ui::i18n::t_args;

#[derive(Clone, PartialEq, Eq)]
pub struct SidebarCommand {
    pub label: String,
    pub(super) ext: String,
    pub(super) id: String,
    revision: u64,
    query: Option<String>,
}

impl SidebarCommand {
    /// Only opted-in search commands accept text. No keystrokes go to the worker.
    pub fn for_query(&self, text: &str) -> Option<Self> {
        let keyword = self.id.strip_prefix("search_")?;
        let (word, value) = text.trim().split_once(char::is_whitespace)?;
        let value = value.trim();
        if !keyword.eq_ignore_ascii_case(word) || !valid_query(value) {
            return None;
        }
        Some(Self {
            query: Some(value.into()),
            label: format!("{} · {value}", self.label),
            ..self.clone()
        })
    }
    pub(crate) fn matches_command(&self, ext: &str, id: &str) -> bool {
        self.ext == ext && self.id == id
    }
}

fn cached(cx: &App) -> Option<Arc<[RenderedSlotSection]>> {
    let model = cx.try_global::<SlotHostGlobal>()?.model.read(cx);
    if is_ext_suppressed(cx)
        || irori_ui::models::viewer_mode(cx)
        || backend(cx).ext_host.host_failure().is_some()
    {
        return None;
    }
    model
        .cache
        .get_arc(UiSlotKind::SidebarPage, "", current_library_revision(cx))
}

pub fn palette_commands(cx: &App) -> Vec<SidebarCommand> {
    if cx.try_global::<AppState>().is_none() || irori_ui::models::viewer_mode(cx) {
        return Vec::new();
    }
    let host = &backend(cx).ext_host;
    let mut items: Vec<_> = host
        .commands(
            irori_extensions::ext_host::CommandTarget::Palette,
            &irori_ui::i18n::language(),
        )
        .into_iter()
        .map(|command| SidebarCommand {
            label: command.label,
            ext: command.ext_id,
            id: command.action_id,
            revision: command.revision,
            query: None,
        })
        .collect();
    let Some(sections) = cached(cx) else {
        return items;
    };
    for sec in sections.iter().take(6) {
        if !host.can_handle_action(&WorkerKey::default_slot(&sec.ext_id), "sidebar_page") {
            continue;
        }
        for node in sec
            .node
            .controls()
            .into_iter()
            .filter(|n| matches!(n, UiSlotNode::Command { .. }))
            .take(6)
        {
            if let UiSlotNode::Command { label, action_id } = node
                && items.len() < 36
                && !items
                    .iter()
                    .any(|entry| entry.ext == sec.ext_id && &entry.id == action_id)
            {
                items.push(SidebarCommand {
                    label: format!("{} · {label}", sec.ext_id),
                    ext: sec.ext_id.clone(),
                    id: action_id.clone(),
                    revision: host.extension_revision(),
                    query: None,
                });
            }
        }
    }
    items
}

struct ActiveSearch(CancellationToken);
impl Global for ActiveSearch {}

pub fn run_palette_command(command: SidebarCommand, w: &mut Window, cx: &mut App) {
    let available = palette_commands(cx);
    if let Some(q) = command.query.as_ref() {
        let Some(original) = available
            .iter()
            .find(|c| c.matches_command(&command.ext, &command.id))
        else {
            return;
        };
        let Some(keyword) = original.id.strip_prefix("search_") else {
            return;
        };
        if original.for_query(&format!("{keyword} {q}")).as_ref() != Some(&command) {
            return;
        }
        if let Some(old) = cx.try_global::<ActiveSearch>() {
            old.0.cancel();
        }
        let cancel = CancellationToken::new();
        cx.set_global(ActiveSearch(cancel.clone()));
        dispatch(
            command.ext,
            command.id,
            Some(Value::String(q.clone())),
            cancel,
            w,
            cx,
        );
        return;
    }
    if !available.contains(&command) {
        return;
    }
    dispatch(
        command.ext,
        command.id,
        None,
        CancellationToken::new(),
        w,
        cx,
    );
}

pub(super) fn control(ext: &str, id: &str, cx: &App) -> Option<UiSlotNode> {
    let sections = cached(cx)?;
    let item = sections.iter().find(|s| s.ext_id == ext)?;
    item.node
        .controls()
        .into_iter()
        .find(|c| match c {
            UiSlotNode::Guide { action_id, .. }
            | UiSlotNode::Input { action_id, .. }
            | UiSlotNode::Toggle { action_id, .. }
            | UiSlotNode::Command { action_id, .. }
            | UiSlotNode::Button { action_id, .. } => action_id == id,
            UiSlotNode::Tabs { tabs, .. } => id
                .strip_prefix("tab:")
                .is_some_and(|key| tabs.iter().any(|tab| tab.id == key)),
            _ => false,
        })
        .cloned()
}

pub(super) fn click(
    ext: String,
    id: String,
    cancel: CancellationToken,
    w: &mut Window,
    cx: &mut App,
) {
    let Some(node) = control(&ext, &id, cx) else {
        return;
    };
    match node {
        UiSlotNode::Input { label, .. } => prompt(ext, id, label, cancel, w, cx),
        UiSlotNode::Toggle { checked, .. } => {
            dispatch(ext, id, Some(Value::Bool(!checked)), cancel, w, cx)
        }
        _ => dispatch(ext, id, None, cancel, w, cx),
    }
}

pub(super) fn valid_query(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= 256 && !value.chars().any(char::is_control)
}

fn prompt(
    ext: String,
    id: String,
    label: String,
    cancel: CancellationToken,
    w: &mut Window,
    cx: &mut App,
) {
    let revision = backend(cx).ext_host.extension_revision();
    let field = cx.new(|cx| InputState::new(w, cx).placeholder(label.clone()));
    let body = field.clone();
    let focus = field.clone();
    open_modal_shell(
        ModalShellSpec {
            title: format!("{ext} · {label}").into(),
            width_rems: 30.,
            ..Default::default()
        },
        Rc::new(move |_, _| Input::new(&body).into_any_element()),
        Some(Rc::new(move |_, cx| {
            let (ext, id, cancel, field, label) = (
                ext.clone(),
                id.clone(),
                cancel.clone(),
                field.clone(),
                label.clone(),
            );
            let cancel_button =
                CapsuleBtn::ghost("ext-dismiss", t("settings.addons.action.cancel"))
                    .on_press(|_, w, cx| w.close_dialog(cx));
            let search = CapsuleBtn::primary("ext-search", t("ui.controller_hint.search"))
                .off(!valid_query(&field.read(cx).value()))
                .on_press(move |_, w, cx| {
                    let query = field.read(cx).value();
                    if !valid_query(&query) {
                        return;
                    }
                    w.close_dialog(cx);
                    if !cancel.is_cancelled()
                        && backend(cx).ext_host.extension_revision() == revision
                        && matches!(control(&ext, &id, cx),
                            Some(UiSlotNode::Input { label: current, .. }) if current == label)
                    {
                        dispatch(
                            ext.clone(),
                            id.clone(),
                            Some(Value::String(query.to_string())),
                            cancel.clone(),
                            w,
                            cx,
                        );
                    }
                });
            modal_footer(
                None,
                vec![cancel_button.into_any_element(), search.into_any_element()],
                cx,
            )
        })),
        w,
        cx,
    );
    w.defer(cx, move |w, cx| focus.update(cx, |s, cx| s.focus(w, cx)));
}

pub(super) fn dispatch(
    ext_id: String,
    action_id: String,
    value: Option<Value>,
    cancel: CancellationToken,
    window: &mut Window,
    cx: &mut App,
) {
    let target_id = ext_id.clone();
    let host = Arc::clone(&backend(cx).ext_host);
    let mut params = build_slot_action_params(UiSlotKind::SidebarPage, &action_id, None);
    if let Some(v) = value
        && let Some(map) = params.as_object_mut()
    {
        map.insert("value".to_owned(), v);
    }
    let revision = host.extension_revision();
    let previous = window.focused(cx);
    let guard = cancel.clone();
    let task = run(cx, async move {
        invoke_slot_action(host, target_id, UiSlotKind::SidebarPage, params, cancel).await
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            if guard.is_cancelled() {
                return;
            }
            let update = cx.update(|w, cx| {
                if revision != backend(cx).ext_host.extension_revision() || is_ext_suppressed(cx) {
                    return;
                }
                match res {
                    Ok(out) => {
                        apply_ext_slot_feedback(
                            out.copy_text,
                            out.notice,
                            t("manage.addons.slot.copied"),
                            w,
                            cx,
                        );
                        if let Some(node) = out.node {
                            let model = install_slot_host(cx);
                            model.update(cx, |m, cx| {
                                if m.cache.replace_section_node(
                                    UiSlotKind::SidebarPage,
                                    "",
                                    &ext_id,
                                    node,
                                ) {
                                    m.bump(cx);
                                    cx.refresh_windows();
                                }
                            });
                        }
                    }
                    Err(err) if !CallCancelledError::is_in(&err) => {
                        tracing::warn!(ext_id = %ext_id, error = %err, "extension ui.action failed");
                        let title = t_args("manage.addons.slot.action_failed", &[("ext", &ext_id)]);
                        restore_ext_slot_focus(previous.as_ref(), w, cx);
                        toast::notify_error(title, &err, w, cx);
                    }
                    Err(_) => {}
                }
            });
            if let Err(e) = update {
                tracing::debug!("sidebar slot action UI update dropped: {e:#}");
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_search_accepts_single_line_unicode() {
        assert!(valid_query(&"界".repeat(256)));
        for input in [" ", "one\ntwo", "bad\0", &"界".repeat(257)] {
            assert!(!valid_query(input));
        }
    }

    #[test]
    fn palette_snapshot_expires_on_reinstall_or_relabel() {
        let original = SidebarCommand {
            label: "Compass · Reset".into(),
            ext: "example.compass".into(),
            id: "reset".into(),
            revision: 1,
            query: None,
        };
        let query = SidebarCommand {
            id: "search_wiki".into(),
            ..original.clone()
        };
        assert_eq!(
            query.for_query("wiki orbital").unwrap().query.as_deref(),
            Some("orbital")
        );
        assert!(query.for_query("wiki ").is_none());
        assert!(query.for_query("news orbital").is_none());
        assert!(original.for_query("reset orbital").is_none());
        let cached = [original.clone()];
        let mut stale = original.clone();
        stale.revision += 1;
        assert!(!cached.contains(&stale));
        let renamed = SidebarCommand {
            label: "Other".into(),
            ..original
        };
        assert!(!cached.contains(&renamed));
    }
}
