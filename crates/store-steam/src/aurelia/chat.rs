//! One opt-in, foreground Steam conversation. The shared Aurelia daemon belongs
//! to the user. Only the short-lived CLI pipes belong to this conversation.

mod protocol;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::process::CancellationToken;
use irori_core::task::BoxFuture;
use irori_core::{Event, Runner};
use tokio::sync::{Mutex, mpsc};
use tokio::time::{sleep, timeout};

use self::protocol::{Frame, HISTORY_SIZE, Live};
use super::AureliaClient;
use crate::SteamStore;

const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
const CHAT_MAX_BYTES: usize = 2_000;
static ACTIVE: Mutex<()> = Mutex::const_new(());

/// No Debug or Serialize. Message bodies never leave the foreground chat.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub from_self: bool,
    pub text: String,
    pub timestamp: u64,
}

#[derive(Clone, Copy)]
pub enum SocialAction {
    Add(u64),
    Remove(u64),
    Presence(bool),
}

pub enum ChatEvent {
    Typing,
    GameInvite,
    Message(ChatMessage),
    History(Vec<ChatMessage>),
    Unconfirmed,
}

/// Map events at the port boundary without a second queue or forwarding task.
pub struct Chat<T> {
    pub messages: Vec<ChatMessage>,
    pub outgoing: mpsc::Sender<String>,
    pub events: mpsc::Receiver<T>,
}

impl SteamStore {
    /// A local availability hint, never authorization to send.
    pub fn chat_available(&self) -> bool {
        !irori_core::net::working_offline()
            && self.aurelia_enabled_and_available()
            && self.friends_identity().is_some()
    }

    fn social_session(self: &Arc<Self>, identity: (u64, u64), friend: u64) -> Result<Session> {
        ensure!(
            self.chat_available() && self.friends_identity() == Some(identity),
            "Steam unavailable"
        );
        let client = self.aurelia_client().context("Aurelia unavailable")?;
        let store = Arc::clone(self);
        let contacts = Arc::clone(self);
        Ok(Session {
            _slot: None,
            client,
            owner: identity.0,
            friend,
            current: Box::new(move |client| {
                store.friends_identity() == Some(identity)
                    && store.aurelia_client().is_some_and(|active| {
                        active.program() == client.program()
                            && active.runs_on_host() == client.runs_on_host()
                    })
            }),
            check_friend: Box::new(move || {
                let store = Arc::clone(&contacts);
                Box::pin(async move {
                    let friends = store
                        .friends(false)
                        .await?
                        .context("Steam friends unavailable")?;
                    ensure!(
                        store.friends_identity() == Some(identity)
                            && friends.is_fresh()
                            && friends.list.iter().any(|row| row.steamid == friend),
                        "Steam friend unavailable"
                    );
                    Ok(())
                })
            }),
            steam_running: || Box::pin(crate::compat::steam_running()),
        })
    }

    pub async fn social_action(
        self: &Arc<Self>,
        identity: (u64, u64),
        action: SocialAction,
    ) -> Result<()> {
        let id = match action {
            SocialAction::Add(id) | SocialAction::Remove(id) => id,
            SocialAction::Presence(_) => 0,
        };
        if !matches!(action, SocialAction::Presence(_)) {
            ensure!(
                id > 76_561_197_960_265_728
                    && id <= 76_561_197_960_265_728 + u64::from(u32::MAX)
                    && id != identity.0,
                "Invalid SteamID"
            );
            let roster = self.friends(true).await?.context("No Steam friends")?;
            ensure!(
                roster.is_fresh()
                    && roster.list.iter().any(|f| f.steamid == id)
                        == matches!(action, SocialAction::Remove(_)),
                "Friendship changed"
            );
        }
        self.social_session(identity, id)?.manage(action).await
    }

    /// Caller supplies the identity that owned the selected row, not whichever
    /// account happens to be active when the asynchronous work begins.
    pub async fn open_chat<T: Send + 'static>(
        self: &Arc<Self>,
        identity: (u64, u64),
        friend: u64,
        cancel: CancellationToken,
        map: fn(ChatEvent) -> T,
    ) -> Result<Chat<T>> {
        ensure!(
            !cancel.is_cancelled()
                && self.chat_available()
                && self.friends_identity() == Some(identity)
                && friend != identity.0
                && friend != 0,
            "Steam chat unavailable"
        );
        let mut changes = self.bus.subscribe();
        // Allow the previous pane to finish closing after quick navigation.
        let slot = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("Steam chat cancelled"),
            result = timeout(Duration::from_secs(2), ACTIVE.lock()) => result?,
        };
        let mut session = self.social_session(identity, friend)?;
        session._slot = Some(slot);
        let invalidated = Box::pin(async move {
            while let Ok(change) = changes.recv().await {
                if matches!(
                    change,
                    Event::AccountChanged(Runner::Steam)
                        | Event::SettingsChanged
                        | Event::Connectivity(false)
                        | Event::SystemSuspending
                ) {
                    return;
                }
            }
            // Lost notifications also invalidate our knowledge of the account.
        });
        session.start(cancel, invalidated, map).await
    }
}

struct Session {
    // Hold through EOF and process cleanup, even when the account is invalidated.
    _slot: Option<tokio::sync::MutexGuard<'static, ()>>,
    client: AureliaClient,
    owner: u64,
    friend: u64,
    current: Box<dyn Fn(&AureliaClient) -> bool + Send + Sync>,
    check_friend: Box<dyn Fn() -> BoxFuture<Result<()>> + Send + Sync>,
    steam_running: fn() -> BoxFuture<Result<bool>>,
}

impl Session {
    fn check_current(&self) -> Result<()> {
        ensure!(
            !irori_core::net::working_offline() && (self.current)(&self.client),
            "Steam chat session changed"
        );
        Ok(())
    }

    async fn initialize(&self) -> Result<(Live, Vec<ChatMessage>)> {
        self.check_current()?;
        (self.check_friend)().await?;
        self.verify_support().await?;
        self.verify_owner().await?;
        // Subscribe first so nothing falls into a history-to-live gap.
        let live = Live::open(self).await?;
        let messages = self.history().await?;
        self.verify_owner().await?;
        Ok((live, messages))
    }

    async fn start<T: Send + 'static>(
        self,
        cancel: CancellationToken,
        mut invalidated: BoxFuture<()>,
        map: fn(ChatEvent) -> T,
    ) -> Result<Chat<T>> {
        let (mut live, messages) = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("Steam chat cancelled"),
            _ = &mut invalidated => bail!("Steam chat no longer available"),
            result = timeout(OPEN_TIMEOUT, self.initialize()) => result??,
        };
        let (outgoing, mut requests) = mpsc::channel(1);
        let (tx, events) = mpsc::channel(32);
        let mut timeline = Timeline::new(messages.clone());
        irori_core::task::spawn_erased(Box::pin(async move {
            let emit = |event| {
                tx.try_send(map(event))
                    .map_err(|_| anyhow::anyhow!("Steam chat receiver unavailable"))
            };
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {}
                _ = &mut invalidated => {}
                _ = tx.closed() => {}
                result = self.run(&mut live, &mut timeline, &mut requests, &emit) => {
                    if result.is_err() {
                        // Never print a CLI error, an event, or a message here.
                        tracing::debug!("Aurelia conversation ended");
                    }
                }
            }
            requests.close();
            live.close().await;
        }));
        Ok(Chat {
            messages,
            outgoing,
            events,
        })
    }

    async fn run(
        &self,
        live: &mut Live,
        timeline: &mut Timeline,
        requests: &mut mpsc::Receiver<String>,
        emit: &Emit<'_>,
    ) -> Result<()> {
        loop {
            tokio::select! {
                frame = live.next() => {
                    self.check_current()?;
                    timeline.receive(frame?, self.friend, emit)?;
                }
                request = requests.recv() => {
                    let Some(text) = request else { return Ok(()) };
                    if !valid_message(&text) {
                        emit(ChatEvent::Unconfirmed)?;
                        continue;
                    }
                    if let Err(error) = self.send(live, timeline, text.trim(), emit).await {
                        emit(ChatEvent::Unconfirmed)?;
                        return Err(error);
                    }
                }
            }
        }
    }

    async fn send(
        &self,
        live: &mut Live,
        timeline: &mut Timeline,
        text: &str,
        emit: &Emit<'_>,
    ) -> Result<()> {
        self.check_current()?;
        timeout(Duration::from_secs(6), (self.check_friend)()).await??;
        self.verify_owner().await?;
        // Get a fresh baseline so an earlier, identical send cannot confirm this one.
        let before = self.history().await?;
        self.verify_owner().await?;
        live.send(text).await?;
        // Aurelia has no delivery ACK on this pipe. One history read, never a resend.
        let refresh = async {
            sleep(Duration::from_millis(600)).await;
            let history = self.history().await?;
            self.verify_owner().await?;
            Ok::<_, anyhow::Error>(history)
        };
        tokio::pin!(refresh);
        let after = loop {
            tokio::select! {
                frame = live.next() => {
                    self.check_current()?;
                    timeline.receive(frame?, self.friend, emit)?;
                }
                result = &mut refresh => break result?,
            }
        };
        if observed_new(&before, &after, text) && observed_new(&timeline.items, &after, text) {
            timeline.reconcile(after);
            emit(ChatEvent::History(timeline.items.clone()))
        } else {
            emit(ChatEvent::Unconfirmed)
        }
    }
}

type Emit<'a> = dyn Fn(ChatEvent) -> Result<()> + Sync + 'a;

fn valid_message(text: &str) -> bool {
    text.len() <= CHAT_MAX_BYTES && !text.trim().is_empty() && !text.chars().any(char::is_control)
}

/// Match by second and multiplicity. Steam history exposes no message ID.
fn observed_new(before: &[ChatMessage], after: &[ChatMessage], text: &str) -> bool {
    let Some(last) = after.iter().rev().find(|m| m.from_self && m.text == text) else {
        return false;
    };
    last.timestamp > 0
        && before
            .iter()
            .rev()
            .find(|m| m.from_self)
            .is_none_or(|m| last.timestamp >= m.timestamp)
        && after.iter().filter(|m| *m == last).count()
            > before.iter().filter(|m| *m == last).count()
}

struct Timeline {
    items: Vec<ChatMessage>,
    overlap: Vec<ChatMessage>,
}

impl Timeline {
    fn new(items: Vec<ChatMessage>) -> Self {
        Self {
            overlap: items.clone(),
            items,
        }
    }

    fn receive(&mut self, frame: Frame, friend: u64, emit: &Emit<'_>) -> Result<()> {
        let item = match frame {
            Frame::Message {
                from,
                text,
                timestamp,
            } if from == friend => ChatMessage {
                from_self: false,
                text,
                timestamp,
            },
            // An echo is a message sent from another device, never a receipt.
            Frame::Echo {
                to,
                text,
                timestamp,
            } if to == friend => ChatMessage {
                from_self: true,
                text,
                timestamp,
            },
            Frame::Typing { from } if from == friend => return emit(ChatEvent::Typing),
            Frame::GameInvite { from } if from == friend => return emit(ChatEvent::GameInvite),
            Frame::Other => return Ok(()),
            _ => bail!("Aurelia chat ended or changed participant"),
        };
        if consume(&mut self.overlap, &item) {
            return Ok(());
        }
        if self.items.len() == HISTORY_SIZE {
            self.items.remove(0);
        }
        self.items.push(item.clone());
        emit(ChatEvent::Message(item))
    }

    fn reconcile(&mut self, mut history: Vec<ChatMessage>) {
        // Preserve live messages that arrived while the snapshot was in flight.
        self.overlap = history.clone();
        let oldest = history.first().map_or(0, |m| m.timestamp);
        for item in self.items.drain(..) {
            if !consume(&mut self.overlap, &item) && item.timestamp >= oldest {
                history.push(item);
            }
        }
        history.sort_by_key(|m| m.timestamp);
        history.drain(..history.len().saturating_sub(HISTORY_SIZE));
        self.items = history;
    }
}

fn consume(messages: &mut Vec<ChatMessage>, item: &ChatMessage) -> bool {
    if let Some(index) = messages.iter().position(|msg| msg == item) {
        messages.swap_remove(index);
        true
    } else {
        false
    }
}
