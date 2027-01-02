//! XDG Desktop Portal `GlobalShortcuts` session wrapper for Linux.

/// Ids of the shortcuts within Irori's portal session.
pub const CLIP_ID: &str = "save-clip";
pub const SCREENSHOT_ID: &str = "screenshot";
pub const QUICK_LAUNCH_ID: &str = "quick-launch";
pub const HUD_TOGGLE_ID: &str = "toggle-hud";

/// Trigger descriptions returned by the portal for each Irori shortcut.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortalShortcutDescriptions {
    pub clip: Option<String>,
    pub screenshot: Option<String>,
    pub quick_launch: Option<String>,
    pub hud_toggle: Option<String>,
}

/// Whether a portal shortcut list already contains any of Irori's shortcuts.
pub fn has_known_shortcut_ids<'a>(mut ids: impl Iterator<Item = &'a str>) -> bool {
    ids.any(|id| {
        matches!(
            id,
            CLIP_ID | SCREENSHOT_ID | QUICK_LAUNCH_ID | HUD_TOGGLE_ID
        )
    })
}

#[cfg(target_os = "linux")]
mod linux {
    use futures::StreamExt as _;

    use super::{
        CLIP_ID, HUD_TOGGLE_ID, PortalShortcutDescriptions, QUICK_LAUNCH_ID, SCREENSHOT_ID,
        has_known_shortcut_ids,
    };

    /// A portal session on a connection of its own.
    pub struct PortalSession {
        portal: ashpd::desktop::global_shortcuts::GlobalShortcuts,
        session: ashpd::desktop::Session<ashpd::desktop::global_shortcuts::GlobalShortcuts>,
    }

    fn describe(
        shortcuts: &[ashpd::desktop::global_shortcuts::Shortcut],
    ) -> PortalShortcutDescriptions {
        let keys = |id: &str| {
            shortcuts
                .iter()
                .find(|s| s.id() == id)
                .map(|s| s.trigger_description().to_owned())
        };
        PortalShortcutDescriptions {
            clip: keys(CLIP_ID),
            screenshot: keys(SCREENSHOT_ID),
            quick_launch: keys(QUICK_LAUNCH_ID),
            hud_toggle: keys(HUD_TOGGLE_ID),
        }
    }

    async fn connect() -> anyhow::Result<(
        ashpd::desktop::global_shortcuts::GlobalShortcuts,
        ashpd::desktop::Session<ashpd::desktop::global_shortcuts::GlobalShortcuts>,
    )> {
        use ashpd::desktop::global_shortcuts::GlobalShortcuts;
        let connection = ashpd::zbus::Connection::session().await?;
        if let Ok(id) = ashpd::AppID::try_from("app.irori.Irori")
            && let Err(e) = ashpd::register_host_app_with_connection(connection.clone(), id).await
        {
            // Older portals have no registry; the shortcut still works.
            tracing::debug!("registering with the desktop portal: {e}");
        }
        let portal = GlobalShortcuts::with_connection(connection).await?;
        let session = portal.create_session(Default::default()).await?;
        Ok((portal, session))
    }

    impl PortalSession {
        /// Attach to an existing portal session without prompting if the user
        /// already bound shortcuts for Irori earlier.
        pub async fn existing() -> anyhow::Result<(Self, PortalShortcutDescriptions)> {
            let (portal, session) = connect().await?;
            let response = portal
                .list_shortcuts(&session, Default::default())
                .await?
                .response()?;
            let shortcuts = response.shortcuts();
            if !has_known_shortcut_ids(shortcuts.iter().map(|s| s.id())) {
                anyhow::bail!("no shortcuts bound yet");
            }
            let desc = describe(shortcuts);
            Ok((Self { portal, session }, desc))
        }

        /// Ask the portal to bind every Irori shortcut (may prompt the user).
        pub async fn bind() -> anyhow::Result<(Self, PortalShortcutDescriptions)> {
            use ashpd::desktop::global_shortcuts::NewShortcut;

            let (portal, session) = connect().await?;
            let shortcuts = [
                NewShortcut::new(CLIP_ID, "Save a clip of the last moments of play")
                    .preferred_trigger("ALT+F10"),
                NewShortcut::new(SCREENSHOT_ID, "Take a screenshot of the game")
                    .preferred_trigger("ALT+F12"),
                NewShortcut::new(QUICK_LAUNCH_ID, "Open Irori's quick launcher")
                    .preferred_trigger("CTRL+ALT+K"),
                NewShortcut::new(HUD_TOGGLE_ID, "Show or hide the performance HUD")
                    .preferred_trigger("SHIFT+F12"),
            ];
            let response = portal
                .bind_shortcuts(&session, &shortcuts, None, Default::default())
                .await?
                .response()?;
            let desc = describe(response.shortcuts());
            Ok((Self { portal, session }, desc))
        }

        /// Listen for activation and rebinding events until the portal session closes.
        pub async fn run_loop(
            self,
            mut on_activated: impl FnMut(&str),
            mut on_changed: impl FnMut(PortalShortcutDescriptions),
        ) {
            let Self { portal, session } = self;
            let (Ok(mut activated), Ok(mut changed)) = (
                portal.receive_activated().await,
                portal.receive_shortcuts_changed().await,
            ) else {
                return;
            };
            loop {
                tokio::select! {
                    Some(event) = activated.next() => on_activated(event.shortcut_id()),
                    Some(event) = changed.next() => on_changed(describe(event.shortcuts())),
                    else => break,
                }
            }
            drop(session);
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::PortalSession;
