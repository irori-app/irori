use super::*;

fn msg(timestamp: u64, from_self: bool) -> ChatMessage {
    ChatMessage {
        from_self,
        text: "same".into(),
        timestamp,
    }
}

#[test]
fn input_is_one_nonempty_bounded_utf8_line() {
    assert!(valid_message("oi, 🎮"));
    assert!(valid_message(&"á".repeat(1_000)));
    for invalid in ["", "  ", "a\nb", "a\rb", "a\0b", "a\tb", &"á".repeat(1_001)] {
        assert!(!valid_message(invalid));
    }
}

#[test]
fn history_evidence_requires_new_self_message_even_for_same_second() {
    let previous = vec![msg(7, true)];
    let same_second = vec![msg(7, true), msg(7, true)];
    assert!(!observed_new(&previous, &previous, "same"));
    assert!(!observed_new(&previous, &[msg(7, false)], "same"));
    assert!(!observed_new(&previous, &[msg(6, true)], "same"));
    assert!(observed_new(&previous, &same_second, "same"));
    assert!(observed_new(&previous, &[msg(8, true)], "same"));
    assert!(!observed_new(&previous, &[msg(8, true)], "different"));
}

#[test]
fn history_overlap_is_consumed_once_and_inflight_messages_survive() -> Result<()> {
    let mut timeline = Timeline::new(vec![msg(5, false)]);
    let receive = || Frame::Message {
        from: 42,
        text: "same".into(),
        timestamp: 5,
    };
    let count = std::sync::atomic::AtomicUsize::new(0);
    let emit = |_| {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    };
    timeline.receive(receive(), 42, &emit)?;
    timeline.receive(receive(), 42, &emit)?;
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 1);
    timeline.reconcile(vec![msg(5, false), msg(6, true)]);
    assert!(timeline.items == vec![msg(5, false), msg(5, false), msg(6, true)]);
    assert!(timeline.receive(receive(), 43, &emit).is_err());
    Ok(())
}

#[cfg(unix)]
mod pipes {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;

    const SCRIPT: &str = r#"#!/bin/sh
cd "${0%/*}" || exit 1
printf '%s\n' "$*" >> args
[ "$1" = "--json" ] || exit 1
case "$2 $3" in
    'capabilities ')
        if [ -f unsupported ]; then
            printf '%s\n' '{"schema":1,"events":["ready","echo","message","closed","error"],"commands":{"chat":{"subcommands":{"open":{}}}}}'
        else
            printf '%s\n' '{"schema":1,"events":["ready","echo","message","closed","error"],"commands":{"chat":{"subcommands":{"open":{},"history":{}}},"config":{"subcommands":{"presence":{}}},"friends":{"subcommands":{"add":{},"remove":{}}}}}'
        fi ;;
    'login --health')
        if [ -f mismatch ]; then
            printf '%s\n' '{"daemon":true,"logged_in":true,"steam_id":9}'
        elif [ -f missing ]; then
            printf '%s\n' '{"daemon":true,"logged_in":true}'
        elif [ -f standalone ]; then
            printf '%s\n' '{"daemon":false,"logged_in":true,"steam_id":1}'
        else
            printf '%s\n' '{"daemon":true,"logged_in":true,"steam_id":1}'
        fi ;;
    'config presence') printf '{"chat_presence":"%s"}' "$4" ;;
    'friends add') printf '{"steam_id":%s,"status":"request_sent"}' "$4" ;;
    'friends remove') printf '{"steam_id":%s,"status":"removed"}' "$4" ;;
    'chat history')
        [ "$4 $5 $6" = "2 --count 40" ] || exit 1
        if [ -f corrupt ]; then
            printf '%s\n' '{"message":"private-contents"}' >&2
            printf '%s\n' '["private-contents"]'
        elif [ -f badsender ]; then
            printf '%s\n' '[{"sender":7,"from_self":false,"message":"secret","timestamp":1}]'
        elif [ -f sent ] && [ ! -f stale ]; then
            printf '%s\n' '[{"sender":1,"from_self":true,"message":"secret","timestamp":7},{"sender":2,"from_self":false,"message":"reply","timestamp":6},{"sender":1,"from_self":true,"message":"secret","timestamp":5}]'
        else
            printf '%s\n' '[{"sender":2,"from_self":false,"message":"reply","timestamp":6},{"sender":1,"from_self":true,"message":"secret","timestamp":5}]'
        fi ;;
    'chat open')
        [ "$4" = 2 ] || exit 1
        if [ -f wrong ]; then
            printf '%s\n' '{"event":"ready","with":3}'
            exit 0
        fi
        printf '%s\n' '{"event":"ready","with":2}'
        printf '%s\n' '{"event":"message","from":2,"text":"reply","timestamp":6}'
        if [ -f incoming ]; then
            printf '%s\n' '{"event":"typing","from":2,"timestamp":7}'
            printf '%s\n' '{"event":"game_invite","from":2,"text":"untrusted","timestamp":7}'
            printf '%s\n' '{"event":"message","from":2,"text":"hi!","timestamp":8}'
        fi
        while IFS= read -r line || [ -n "$line" ]; do
            printf x >> sent
            [ "$line" = secret ] || : > unexpected
            if [ -f fail ]; then
                printf '%s\n' '{"event":"error","message":"private-contents"}'
            elif [ -f echo ]; then
                printf '%s\n' '{"event":"echo","to":2,"text":"secret","timestamp":7}'
            fi
        done
        : > eof
        printf '%s\n' '{"event":"closed","with":2}' ;;
    *) exit 1 ;;
esac
"#;

    fn fixture() -> Result<(TempDir, Session)> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("mock-aurelia");
        fs::write(&path, SCRIPT)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        Ok((
            temp,
            Session {
                _slot: None,
                client: AureliaClient::from_path(path),
                owner: 1,
                friend: 2,
                current: Box::new(|_| true),
                check_friend: Box::new(|| Box::pin(async { Ok(()) })),
                steam_running: || Box::pin(async { Ok(false) }),
            },
        ))
    }

    #[tokio::test]
    async fn social_actions_verify_owner_and_never_retry_mutations() -> Result<()> {
        let (temp, session) = fixture()?;
        for action in [
            SocialAction::Add(2),
            SocialAction::Remove(2),
            SocialAction::Presence(false),
            SocialAction::Presence(true),
        ] {
            session.manage(action).await?;
        }
        fs::write(temp.path().join("mismatch"), [])?;
        assert!(session.manage(SocialAction::Remove(2)).await.is_err());
        fs::write(temp.path().join("unsupported"), [])?;
        assert!(session.manage(SocialAction::Presence(true)).await.is_err());
        let args = fs::read_to_string(temp.path().join("args"))?;
        for cmd in [
            "friends add 2",
            "friends remove 2",
            "config presence offline",
            "config presence online",
        ] {
            assert_eq!(args.matches(cmd).count(), 1);
        }
        Ok(())
    }

    async fn start(session: Session, cancel: &CancellationToken) -> Result<Chat<ChatEvent>> {
        session
            .start(
                cancel.clone(),
                Box::pin(std::future::pending()),
                std::convert::identity,
            )
            .await
    }

    async fn next(chat: &mut Chat<ChatEvent>) -> Result<Option<ChatEvent>> {
        Ok(timeout(Duration::from_secs(4), chat.events.recv()).await?)
    }

    async fn close(
        chat: &mut Chat<ChatEvent>,
        cancel: &CancellationToken,
        dir: &Path,
    ) -> Result<()> {
        cancel.cancel();
        assert!(next(chat).await?.is_none());
        assert!(dir.join("eof").is_file());
        assert!(!dir.join("unexpected").exists());
        assert!(!fs::read_to_string(dir.join("args"))?.contains("secret"));
        Ok(())
    }

    #[tokio::test]
    async fn startup_rejects_cancelled_or_stale_selection_before_any_command() -> Result<()> {
        let (temp, session) = fixture()?;
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert!(start(session, &cancelled).await.is_err());
        assert!(!temp.path().join("args").exists());
        let (temp, mut session) = fixture()?;
        session.current = Box::new(|_| false);
        assert!(start(session, &CancellationToken::new()).await.is_err());
        assert!(!temp.path().join("args").exists());
        Ok(())
    }

    #[tokio::test]
    async fn opening_fails_closed_without_disclosing_private_output() -> Result<()> {
        for case in [
            "unsupported",
            "standalone",
            "missing",
            "mismatch",
            "official",
            "wrong",
            "corrupt",
            "badsender",
        ] {
            let (temp, mut session) = fixture()?;
            fs::write(temp.path().join(case), [])?;
            if case == "official" {
                session.steam_running = || Box::pin(async { Ok(true) });
            }
            let failure = start(session, &CancellationToken::new())
                .await
                .err()
                .context("expected chat startup rejection")?;
            assert!(!format!("{failure:#}").contains("private-contents"));
            assert!(!temp.path().join("sent").exists());
            if !matches!(case, "wrong" | "corrupt" | "badsender") {
                assert!(!fs::read_to_string(temp.path().join("args"))?.contains("chat open"));
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn close_and_invalid_input_never_send_a_line() -> Result<()> {
        let (temp, session) = fixture()?;
        let cancel = CancellationToken::new();
        let mut chat = start(session, &cancel).await?;
        for line in ["draft\nsend", "x\r", "  ", &"x".repeat(2_001)] {
            chat.outgoing.try_send(line.into())?;
            assert!(matches!(
                next(&mut chat).await?,
                Some(ChatEvent::Unconfirmed)
            ));
        }
        close(&mut chat, &cancel, temp.path()).await?;
        assert!(!temp.path().join("sent").exists());
        Ok(())
    }

    #[tokio::test]
    async fn incoming_is_live_and_one_explicit_send_is_reconciled_once() -> Result<()> {
        let (temp, session) = fixture()?;
        fs::write(temp.path().join("incoming"), [])?;
        let cancel = CancellationToken::new();
        let mut chat = start(session, &cancel).await?;
        assert_eq!(chat.messages.len(), 2);
        assert!(
            chat.messages
                .first()
                .is_some_and(|m| m.timestamp == 5 && m.from_self)
        );
        assert!(matches!(next(&mut chat).await?, Some(ChatEvent::Typing)));
        assert!(matches!(
            next(&mut chat).await?,
            Some(ChatEvent::GameInvite)
        ));
        assert!(
            matches!(next(&mut chat).await?, Some(ChatEvent::Message(m)) if !m.from_self && m.text == "hi!")
        );
        chat.outgoing.try_send("  secret  ".into())?;
        let Some(ChatEvent::History(history)) = next(&mut chat).await? else {
            bail!("missing history");
        };
        assert_eq!(history.len(), 4);
        assert!(history.last().is_some_and(|m| m.text == "hi!"));
        close(&mut chat, &cancel, temp.path()).await?;
        assert_eq!(fs::read(temp.path().join("sent"))?, b"x");
        Ok(())
    }

    #[tokio::test]
    async fn unknown_delivery_and_echo_never_trigger_retry() -> Result<()> {
        for case in ["fail", "echo", "stale"] {
            let (temp, session) = fixture()?;
            fs::write(temp.path().join(case), [])?;
            let cancel = CancellationToken::new();
            let mut chat = start(session, &cancel).await?;
            chat.outgoing.try_send("secret".into())?;
            if case == "echo" {
                assert!(
                    matches!(next(&mut chat).await?, Some(ChatEvent::Message(m)) if m.from_self)
                );
            }
            assert!(matches!(
                next(&mut chat).await?,
                Some(ChatEvent::Unconfirmed)
            ));
            close(&mut chat, &cancel, temp.path()).await?;
            assert_eq!(fs::read(temp.path().join("sent"))?, b"x");
        }
        Ok(())
    }

    #[tokio::test]
    async fn losing_friendship_before_send_writes_nothing() -> Result<()> {
        let (temp, mut session) = fixture()?;
        let removed = temp.path().join("removed");
        let marker = removed.clone();
        session.check_friend = Box::new(move || {
            let present = !marker.exists();
            Box::pin(async move {
                ensure!(present, "Friend unavailable");
                Ok(())
            })
        });
        let cancel = CancellationToken::new();
        let mut chat = start(session, &cancel).await?;
        fs::write(removed, [])?;
        chat.outgoing.try_send("secret".into())?;
        assert!(matches!(
            next(&mut chat).await?,
            Some(ChatEvent::Unconfirmed)
        ));
        close(&mut chat, &cancel, temp.path()).await?;
        assert!(!temp.path().join("sent").exists());
        Ok(())
    }

    #[tokio::test]
    async fn different_daemon_account_before_send_writes_nothing() -> Result<()> {
        let (temp, session) = fixture()?;
        let cancel = CancellationToken::new();
        let mut chat = start(session, &cancel).await?;
        fs::write(temp.path().join("mismatch"), [])?;
        chat.outgoing.try_send("secret".into())?;
        assert!(matches!(
            next(&mut chat).await?,
            Some(ChatEvent::Unconfirmed)
        ));
        close(&mut chat, &cancel, temp.path()).await?;
        assert!(!temp.path().join("sent").exists());
        Ok(())
    }
}

#[test]
fn signals_from_another_participant_fail_closed() {
    let mut timeline = Timeline::new(vec![]);
    for frame in [Frame::Typing { from: 3 }, Frame::GameInvite { from: 3 }] {
        assert!(
            timeline
                .receive(frame, 2, &|_| panic!("unexpected event"))
                .is_err()
        );
    }
    assert!(timeline.items.is_empty());
}
