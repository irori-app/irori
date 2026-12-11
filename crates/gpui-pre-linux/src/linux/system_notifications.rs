//! System notifications over the XDG notifications D-Bus interface, via
//! `notify-rust`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{
    ForegroundExecutor, SharedString, SystemNotification, SystemNotificationResponse,
    SystemNotificationStyle, Task,
};

/// The XDG action key invoked when the user activates the notification body
/// rather than a specific action button.
const DEFAULT_ACTION: &str = "default";

type ResponseCallback = Rc<RefCell<Option<Box<dyn FnMut(SystemNotificationResponse)>>>>;

/// The notifications on screen or in the server's history, by tag. A tag
/// posted again closes its older notification and shows a new one: passing
/// the old id as `replaces_id` instead would, on KDE Plasma, update a
/// notification whose popup already timed out in its history without showing
/// anything. Each post bumps the tag's generation, so a listener that hears
/// its notification close after the tag moved on leaves the newer entry be.
struct LiveTags<H>(Mutex<HashMap<SharedString, LiveTag<H>>>);

struct LiveTag<H> {
    generation: u64,
    handle: Option<Arc<H>>,
}

impl<H> Default for LiveTags<H> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<H> LiveTags<H> {
    /// Start a post of `tag`: its generation, and the notification to close.
    fn post(&self, tag: &SharedString) -> (u64, Option<Arc<H>>) {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = live.entry(tag.clone()).or_insert(LiveTag {
            generation: 0,
            handle: None,
        });
        entry.generation = entry.generation.wrapping_add(1);
        (entry.generation, entry.handle.take())
    }

    fn shown(&self, tag: &SharedString, generation: u64, handle: Arc<H>) {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = live.get_mut(tag).filter(|e| e.generation == generation) {
            entry.handle = Some(handle);
        }
    }

    fn is_current(&self, tag: &SharedString, generation: u64) -> bool {
        let live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        live.get(tag).is_some_and(|e| e.generation == generation)
    }

    fn closed(&self, tag: &SharedString, generation: u64) {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if live.get(tag).is_some_and(|e| e.generation == generation) {
            live.remove(tag);
        }
    }
}

pub(crate) struct SystemNotificationState {
    response_sender: mpsc::UnboundedSender<SystemNotificationResponse>,
    response_receiver: Option<mpsc::UnboundedReceiver<SystemNotificationResponse>>,
    callback: ResponseCallback,
    live: Arc<LiveTags<notify_rust::NotificationHandle>>,
    _response_task: Option<Task<()>>,
}

impl SystemNotificationState {
    pub(crate) fn new() -> Self {
        let (response_sender, response_receiver) = mpsc::unbounded();
        Self {
            response_sender,
            response_receiver: Some(response_receiver),
            callback: Rc::new(RefCell::new(None)),
            live: Arc::default(),
            _response_task: None,
        }
    }

    pub(crate) fn show(
        &self,
        app_identifier: Option<&str>,
        app_name: Option<&str>,
        notification: SystemNotification,
        style: &SystemNotificationStyle,
    ) {
        let (built, action_ids) =
            build_notification(app_identifier, app_name, &notification, style);

        let sender = self.response_sender.clone();
        let tag = notification.tag.clone();
        let live = self.live.clone();
        let (generation, replaces) = live.post(&tag);
        // Closing, `show` and the wait for an action talk to the session bus
        // and block until the notification closes, so they run off the UI
        // thread.
        let spawn_result = std::thread::Builder::new()
            .name("system-notification".to_string())
            .spawn(move || {
                if let Some(older) = replaces {
                    futures::executor::block_on(older.close_async());
                }
                let mut built = built;
                if server_reads_markup() {
                    built.body = escape_markup(&built.body);
                }
                let handle = match built.show() {
                    Ok(handle) => Arc::new(handle),
                    Err(error) => {
                        log::warn!("failed to show system notification: {error}");
                        return;
                    }
                };
                live.shown(&tag, generation, handle.clone());
                futures::executor::block_on(handle.wait_for_action_async(|response| {
                    if !live.is_current(&tag, generation) {
                        return;
                    }
                    let transport_id = match response {
                        notify_rust::NotificationResponse::Default => DEFAULT_ACTION,
                        notify_rust::NotificationResponse::Action(id) => id.as_str(),
                        _ => return,
                    };
                    let Some(action_id) = response_action_id(transport_id, &action_ids) else {
                        log::warn!("system notification returned unknown action {transport_id:?}");
                        return;
                    };
                    sender
                        .unbounded_send(SystemNotificationResponse {
                            tag: tag.clone(),
                            action_id,
                        })
                        .ok();
                }));
                live.closed(&tag, generation);
            });
        if let Err(error) = spawn_result {
            log::warn!("failed to spawn system notification thread: {error}");
        }
    }

    pub(crate) fn dismiss(&self, _tag: &str) {
        // The XDG notifications protocol only allows closing via the
        // server-assigned id on a live handle, which `wait_for_action`
        // consumes; stale notifications simply age out of the shade.
    }

    pub(crate) fn on_response(
        &mut self,
        executor: &ForegroundExecutor,
        callback: Box<dyn FnMut(SystemNotificationResponse)>,
    ) {
        *self.callback.borrow_mut() = Some(callback);

        // Responses arrive from per-notification threads; this task hands
        // them to the registered callback on the main thread.
        if let Some(mut receiver) = self.response_receiver.take() {
            let callback = self.callback.clone();
            self._response_task = Some(executor.spawn(async move {
                while let Some(response) = receiver.next().await {
                    // Take the callback out for the call: it may re-enter the
                    // platform or replace itself.
                    let taken = callback.borrow_mut().take();
                    if let Some(mut taken) = taken {
                        taken(response);
                        callback.borrow_mut().get_or_insert(taken);
                    }
                }
            }));
        }
    }
}

/// Whether the notification server reads markup in bodies (`body-markup`).
/// Bodies are plain text, so on such a server `&`, `<` and `>` (a game called
/// "Ratchet & Clank", an error naming `<path>`) are escaped to show as
/// written. Asked once; a failed query is asked again next time.
fn server_reads_markup() -> bool {
    static READS_MARKUP: OnceLock<bool> = OnceLock::new();
    if let Some(known) = READS_MARKUP.get() {
        return *known;
    }
    match notify_rust::get_capabilities() {
        Ok(caps) => *READS_MARKUP.get_or_init(|| caps.iter().any(|c| c == "body-markup")),
        Err(error) => {
            log::warn!("failed to read notification server capabilities: {error}");
            true
        }
    }
}

/// `text` with the characters notification markup reads escaped.
fn escape_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

fn build_notification(
    app_identifier: Option<&str>,
    app_name: Option<&str>,
    notification: &SystemNotification,
    style: &SystemNotificationStyle,
) -> (notify_rust::Notification, HashMap<String, SharedString>) {
    let mut builder = notify_rust::Notification::new();
    if let Some(app_name) = app_name {
        builder.appname(app_name);
    }
    if let Some(desktop_id) = app_identifier
        .map(str::trim)
        .map(|id| id.strip_suffix(".desktop").unwrap_or(id))
        .filter(|id| !id.is_empty())
    {
        builder
            .icon(desktop_id)
            .hint(notify_rust::Hint::DesktopEntry(desktop_id.to_owned()));
    }
    // `image-path` sits beside the app icon: servers keep the icon named by
    // the desktop entry in the header.
    if let Some(image) = style.image.as_deref().and_then(|p| p.to_str()) {
        builder.image_path(image);
    }
    if let Some(category) = &style.category {
        builder.hint(notify_rust::Hint::Category(category.to_string()));
    }
    if let Some(timeout) = style.timeout {
        builder.timeout(if timeout.is_zero() {
            notify_rust::Timeout::Never
        } else {
            notify_rust::Timeout::Milliseconds(
                u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX),
            )
        });
    }
    builder.urgency(if style.low_priority {
        notify_rust::Urgency::Low
    } else {
        notify_rust::Urgency::Normal
    });
    builder
        .summary(&notification.title)
        .body(&notification.body)
        .action(DEFAULT_ACTION, DEFAULT_ACTION);
    let mut action_ids = HashMap::new();
    for (index, action) in notification.actions.iter().enumerate() {
        let transport_id = format!("gpui-action-{index}");
        builder.action(&transport_id, &action.label);
        action_ids.insert(transport_id, action.id.clone());
    }
    (builder.finalize(), action_ids)
}

fn response_action_id(
    transport_id: &str,
    action_ids: &HashMap<String, SharedString>,
) -> Option<Option<SharedString>> {
    if transport_id == DEFAULT_ACTION {
        Some(None)
    } else {
        action_ids.get(transport_id).cloned().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caller_action_ids_do_not_collide_with_transport_action_ids() {
        let action_ids = HashMap::from([
            ("gpui-action-0".to_string(), SharedString::from("default")),
            ("gpui-action-1".to_string(), SharedString::from("__closed")),
        ]);

        assert_eq!(response_action_id(DEFAULT_ACTION, &action_ids), Some(None));
        assert_eq!(
            response_action_id("gpui-action-0", &action_ids),
            Some(Some("default".into()))
        );
        assert_eq!(
            response_action_id("gpui-action-1", &action_ids),
            Some(Some("__closed".into()))
        );
        assert_eq!(response_action_id("unknown", &action_ids), None);
    }

    fn sample_notification() -> SystemNotification {
        SystemNotification {
            tag: "irori-0".into(),
            title: "ZeroRanger installed".into(),
            body: "".into(),
            actions: Vec::new(),
        }
    }

    #[test]
    fn build_notification_adds_style_hints_and_timeout() {
        let style = SystemNotificationStyle {
            image: Some("/cache/thumbs/cover-160.jpg".into()),
            category: Some("transfer.complete".into()),
            low_priority: true,
            sound: false,
            timeout: Some(std::time::Duration::from_secs(15)),
        };
        let (built, _) =
            build_notification(Some("irori"), Some("Irori"), &sample_notification(), &style);

        assert_eq!(built.icon, "irori");
        for hint in [
            notify_rust::Hint::ImagePath("/cache/thumbs/cover-160.jpg".to_owned()),
            notify_rust::Hint::Category("transfer.complete".to_owned()),
            notify_rust::Hint::Urgency(notify_rust::Urgency::Low),
        ] {
            assert!(built.hints.contains(&hint), "missing {hint:?}");
        }
        assert_eq!(built.timeout, notify_rust::Timeout::Milliseconds(15_000));

        let (plain, _) = build_notification(
            Some("irori"),
            Some("Irori"),
            &sample_notification(),
            &SystemNotificationStyle::default(),
        );
        assert_eq!(
            plain.timeout,
            notify_rust::Timeout::Default,
            "the desktop's own setting"
        );

        let until_closed = SystemNotificationStyle {
            timeout: Some(std::time::Duration::ZERO),
            ..SystemNotificationStyle::default()
        };
        let (kept, _) = build_notification(
            Some("irori"),
            Some("Irori"),
            &sample_notification(),
            &until_closed,
        );
        assert_eq!(kept.timeout, notify_rust::Timeout::Never);
    }

    #[test]
    fn escape_markup_keeps_plain_text_as_written() {
        assert_eq!(
            escape_markup("Ratchet & Clank, <Untitled> > 2"),
            "Ratchet &amp; Clank, &lt;Untitled&gt; &gt; 2"
        );
        assert_eq!(escape_markup("Ready to play · ✅"), "Ready to play · ✅");
    }

    #[test]
    fn reposted_tag_closes_the_older_notification() {
        let live = LiveTags::<u32>::default();
        let tag = SharedString::from("irori-dl");

        let (first, older) = live.post(&tag);
        assert_eq!(older, None);
        live.shown(&tag, first, Arc::new(7));

        let (second, older) = live.post(&tag);
        assert_eq!(
            older.as_deref(),
            Some(&7),
            "closed before the new one shows"
        );
        live.shown(&tag, second, Arc::new(8));
        assert!(!live.is_current(&tag, first));
        assert!(live.is_current(&tag, second));

        // The older listener closing leaves the newer one's entry alone.
        live.closed(&tag, first);
        assert!(live.is_current(&tag, second));
        live.closed(&tag, second);
        let (third, older) = live.post(&tag);
        assert_eq!((third, older), (1, None));
    }

    #[test]
    fn build_notification_sets_icon_and_desktop_entry_from_app_identifier() {
        let (built, _) = build_notification(
            Some("irori"),
            Some("Irori"),
            &sample_notification(),
            &SystemNotificationStyle::default(),
        );

        assert_eq!(built.appname, "Irori");
        assert_eq!(built.icon, "irori");
        assert!(
            built
                .hints
                .contains(&notify_rust::Hint::DesktopEntry("irori".to_owned()))
        );
    }

    #[test]
    fn build_notification_strips_desktop_suffix_from_app_identifier() {
        let (built, _) = build_notification(
            Some("app.irori.Irori.desktop"),
            Some("Irori"),
            &sample_notification(),
            &SystemNotificationStyle::default(),
        );

        assert_eq!(built.icon, "app.irori.Irori");
        assert!(built.hints.contains(&notify_rust::Hint::DesktopEntry(
            "app.irori.Irori".to_owned()
        )));
    }

    #[test]
    fn build_notification_omits_icon_and_desktop_entry_when_identifier_is_empty() {
        for identifier in [None, Some(""), Some("   "), Some(".desktop")] {
            let (built, _) = build_notification(
                identifier,
                Some("Irori"),
                &sample_notification(),
                &SystemNotificationStyle::default(),
            );

            assert!(built.icon.is_empty());
            assert!(
                !built
                    .hints
                    .iter()
                    .any(|hint| matches!(hint, notify_rust::Hint::DesktopEntry(_)))
            );
        }
    }
}
