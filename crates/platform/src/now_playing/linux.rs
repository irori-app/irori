//! Linux MPRIS2 event-driven watcher over `ashpd::zbus` (`async-io`).
//!
//! Uses a dedicated `signal_conn` with `MessageStream::for_match_rule` and a
//! separate `query_conn` with stateless `call_method` (`GetAll`) RPCs so the
//! signal stream can never deadlock against in-flight property queries.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::Result;
use ashpd::zbus::zvariant::{OwnedValue, Value};
use ashpd::zbus::{Connection, MatchRule, MessageStream};
use futures::{FutureExt as _, StreamExt as _};
use irori_core::{Event, EventBus};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use super::{MediaPlayerInfo, NowPlayingService, volume_to_percent};

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const MPRIS_ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const MPRIS_PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PLASMA_BROWSER_ID: &str = "org.mpris.MediaPlayer2.plasma-browser-integration";
const DBUS_PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";
const MAX_IDENTITY_CACHE_ENTRIES: usize = 64;

/// Cached immutable MPRIS `Identity` strings keyed by D-Bus well-known name.
/// Pruned on every `refresh_all` pass so vanished players never leak memory.
static IDENTITY_CACHE: Lazy<Mutex<HashMap<String, String>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Shared session D-Bus connection reused by playback controls (`play_pause`,
/// `next`, `previous`, `set_volume`). Invalidated automatically on RPC error.
static CONTROL_CONN: Lazy<Mutex<Option<Connection>>> = Lazy::new(|| Mutex::new(None));

fn prune_identity_cache(active_names: &[String]) {
    let active: HashSet<&str> = active_names.iter().map(String::as_str).collect();
    IDENTITY_CACHE
        .lock()
        .retain(|bus_name, _| active.contains(bus_name.as_str()));
}

fn cache_identity(bus_name: &str, identity: &str) {
    let mut cache = IDENTITY_CACHE.lock();
    if cache.len() >= MAX_IDENTITY_CACHE_ENTRIES && !cache.contains_key(bus_name) {
        cache.clear();
    }
    cache.insert(bus_name.to_string(), identity.to_string());
}

async fn session_control_conn() -> Result<Connection> {
    if let Some(conn) = CONTROL_CONN.lock().clone() {
        return Ok(conn);
    }
    let conn = Connection::session().await?;
    *CONTROL_CONN.lock() = Some(conn.clone());
    Ok(conn)
}

fn invalidate_control_conn() {
    *CONTROL_CONN.lock() = None;
}

struct RawPlayer {
    info: MediaPlayerInfo,
    kde_pid: Option<u32>,
}

/// Revision fingerprint for a local `file://` artwork file based on its
/// modification timestamp and byte length. Returns `0` for remote URLs or
/// unreadable paths.
pub(crate) fn local_file_revision(art_url: Option<&str>) -> u64 {
    let Some(url) = art_url else {
        return 0;
    };
    let path = if let Some(p) = url.strip_prefix("file://") {
        Path::new(p)
    } else if Path::new(url).is_absolute() {
        Path::new(url)
    } else {
        return 0;
    };
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    mtime_ns.hash(&mut hasher);
    meta.len().hash(&mut hasher);
    let rev = hasher.finish();
    if rev == 0 { 1 } else { rev }
}

fn value_as_u32(v: &OwnedValue) -> Option<u32> {
    u32::try_from(v)
        .ok()
        .or_else(|| i32::try_from(v).ok().and_then(|n| u32::try_from(n).ok()))
        .or_else(|| i64::try_from(v).ok().and_then(|n| u32::try_from(n).ok()))
        .or_else(|| u64::try_from(v).ok().and_then(|n| u32::try_from(n).ok()))
}

fn parse_instance_pid(bus_name: &str) -> Option<u32> {
    let (_, tail) = bus_name.rsplit_once(".instance")?;
    tail.parse::<u32>().ok()
}

fn normalized_track_base(title: &str) -> String {
    let base = title
        .split_once(" | ")
        .map(|(left, _)| left)
        .unwrap_or(title)
        .trim();
    base.to_ascii_lowercase()
}

fn same_browser_track(plasma: &MediaPlayerInfo, raw: &MediaPlayerInfo) -> bool {
    if plasma.playing != raw.playing {
        return false;
    }
    let a = normalized_track_base(&plasma.title);
    let b = normalized_track_base(&raw.title);
    !a.is_empty() && a == b
}

/// Remove raw Chromium/Firefox `*.instance<pid>` MPRIS entries ONLY when
/// `plasma-browser-integration` is already bridging that same browser PID AND
/// the same active tab/track (same playback state and matching base title).
/// If `plasma-browser-integration` is stuck on a different paused tab while the
/// browser instance is actively playing another tab (e.g. YouTube Music), keep
/// the browser instance so playback controls reach the live music tab.
fn dedup_browser_players(raw: Vec<RawPlayer>) -> Vec<MediaPlayerInfo> {
    let plasma_entries: Vec<(u32, &MediaPlayerInfo)> = raw
        .iter()
        .filter(|r| r.info.id.starts_with(PLASMA_BROWSER_ID))
        .filter_map(|r| r.kde_pid.map(|pid| (pid, &r.info)))
        .collect();
    if plasma_entries.is_empty() {
        return raw.into_iter().map(|r| r.info).collect();
    }
    let drop_ids: HashSet<String> = raw
        .iter()
        .filter(|r| !r.info.id.starts_with(PLASMA_BROWSER_ID))
        .filter(|r| {
            parse_instance_pid(&r.info.id).is_some_and(|pid| {
                plasma_entries
                    .iter()
                    .any(|(p_pid, p_info)| *p_pid == pid && same_browser_track(p_info, &r.info))
            })
        })
        .map(|r| r.info.id.clone())
        .collect();
    raw.into_iter()
        .filter(|r| !drop_ids.contains(&r.info.id))
        .map(|r| r.info)
        .collect()
}

fn fallback_identity(bus_name: &str) -> String {
    bus_name
        .strip_prefix(MPRIS_PREFIX)
        .unwrap_or(bus_name)
        .split('.')
        .next()
        .unwrap_or("Player")
        .to_string()
}

async fn read_player(conn: &Connection, bus_name: &str) -> Option<RawPlayer> {
    let props_reply = conn
        .call_method(
            Some(bus_name),
            MPRIS_PATH,
            Some(DBUS_PROPS_IFACE),
            "GetAll",
            &(MPRIS_PLAYER_IFACE,),
        )
        .await
        .ok()?;
    let props: HashMap<String, OwnedValue> = props_reply.body().deserialize().ok()?;

    let status = props
        .get("PlaybackStatus")
        .and_then(|v| <&str>::try_from(v).ok())
        .unwrap_or_default();
    if status.eq_ignore_ascii_case("Stopped") {
        return None;
    }
    let playing = status == "Playing";

    let cached_identity = IDENTITY_CACHE.lock().get(bus_name).cloned();
    let identity = match cached_identity {
        Some(cached) => cached,
        None => {
            let fetched = conn
                .call_method(
                    Some(bus_name),
                    MPRIS_PATH,
                    Some(DBUS_PROPS_IFACE),
                    "Get",
                    &(MPRIS_ROOT_IFACE, "Identity"),
                )
                .await
                .ok()
                .and_then(|r| r.body().deserialize::<OwnedValue>().ok())
                .and_then(|v| String::try_from(v).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(ref name) = fetched {
                cache_identity(bus_name, name);
            }
            fetched.unwrap_or_else(|| fallback_identity(bus_name))
        }
    };

    let volume_percent = props
        .get("Volume")
        .and_then(|v| f64::try_from(v).ok())
        .map(volume_to_percent);

    let meta: HashMap<String, OwnedValue> = props
        .get("Metadata")
        .and_then(|v| HashMap::<String, OwnedValue>::try_from(v.clone()).ok())
        .unwrap_or_default();

    let title = meta
        .get("xesam:title")
        .and_then(|v| <&str>::try_from(v).ok())
        .unwrap_or_default()
        .trim()
        .to_string();

    let artist = meta
        .get("xesam:artist")
        .and_then(|v| {
            if let Ok(list) = Vec::<String>::try_from(v.clone()) {
                Some(list.join(", "))
            } else {
                <&str>::try_from(v).ok().map(str::to_owned)
            }
        })
        .unwrap_or_default()
        .trim()
        .to_string();

    let album = meta
        .get("xesam:album")
        .and_then(|v| <&str>::try_from(v).ok())
        .unwrap_or_default()
        .trim()
        .to_string();

    let art_url = meta
        .get("mpris:artUrl")
        .and_then(|v| <&str>::try_from(v).ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let art_rev = local_file_revision(art_url.as_deref());

    let duration_us = meta
        .get("mpris:length")
        .and_then(|v| {
            i64::try_from(v)
                .ok()
                .and_then(|n| u64::try_from(n).ok())
                .or_else(|| u64::try_from(v).ok())
        })
        .unwrap_or(0);

    let kde_pid = meta.get("kde:pid").and_then(value_as_u32);

    Some(RawPlayer {
        info: MediaPlayerInfo {
            id: bus_name.to_string(),
            identity,
            title,
            artist,
            album,
            art_url,
            art_rev,
            playing,
            volume_percent,
            duration_secs: duration_us / 1_000_000,
        },
        kde_pid,
    })
}

/// Detect whether any player changed its track title/artist while its local
/// `file://` artwork file has not been overwritten yet (typical when KDE's
/// `plasma-browser-integration` fetches the new thumbnail asynchronously and
/// overwrites the same temp file in place without emitting another D-Bus signal).
fn local_art_pending_overwrite(
    before: &[MediaPlayerInfo],
    after: &[MediaPlayerInfo],
) -> Vec<(String, String, u64)> {
    let mut pending = Vec::new();
    for now in after {
        let Some(url) = now.art_url.as_deref() else {
            continue;
        };
        if !url.starts_with("file://") {
            continue;
        }
        let Some(prev) = before.iter().find(|p| p.id == now.id) else {
            continue;
        };
        let track_changed = prev.title != now.title || prev.artist != now.artist;
        let same_art = prev.art_url.as_deref() == Some(url) && prev.art_rev == now.art_rev;
        if track_changed && same_art {
            pending.push((now.id.clone(), url.to_string(), now.art_rev));
        }
    }
    pending
}

async fn refresh_all(conn: &Connection, service: &Arc<NowPlayingService>, bus: &EventBus) {
    let Ok(reply) = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListNames",
            &(),
        )
        .await
    else {
        return;
    };
    let Ok(names) = reply.body().deserialize::<Vec<String>>() else {
        return;
    };
    let mpris_names: Vec<String> = names
        .into_iter()
        .filter(|s| s.starts_with(MPRIS_PREFIX))
        .collect();
    prune_identity_cache(&mpris_names);
    let raw: Vec<RawPlayer> =
        futures::future::join_all(mpris_names.iter().map(|s| read_player(conn, s)))
            .await
            .into_iter()
            .flatten()
            .filter(|entry| !entry.info.title.is_empty() || entry.info.playing)
            .collect();
    let mut players = dedup_browser_players(raw);
    players.sort_by(|a, b| a.id.cmp(&b.id));

    let before = service.snapshot().players;
    let pending_art = local_art_pending_overwrite(&before, &players);

    if service.update(|s| {
        s.players = players;
        if let Some(sel) = &s.selected
            && !s.players.iter().any(|p| &p.id == sel)
        {
            s.selected = None;
        }
    }) {
        bus.emit(Event::NowPlayingChanged);
    }

    if !pending_art.is_empty() {
        let svc = service.clone();
        let bus = bus.clone();
        tokio::spawn(async move {
            for delay in [Duration::from_millis(450), Duration::from_millis(1200)] {
                tokio::time::sleep(delay).await;
                let mut updated = false;
                let mut still_waiting = false;
                let changed = svc.update(|s| {
                    for (id, url, old_rev) in &pending_art {
                        if let Some(p) = s.players.iter_mut().find(|p| &p.id == id)
                            && p.art_url.as_deref() == Some(url.as_str())
                        {
                            let new_rev = local_file_revision(Some(url.as_str()));
                            if new_rev != *old_rev {
                                p.art_rev = new_rev;
                                updated = true;
                            } else {
                                still_waiting = true;
                            }
                        }
                    }
                });
                if changed {
                    bus.emit(Event::NowPlayingChanged);
                }
                if updated || !still_waiting {
                    break;
                }
            }
        });
    }
}

pub(super) async fn watch(service: Arc<NowPlayingService>, bus: EventBus) {
    let Ok(signal_conn) = Connection::session().await else {
        return;
    };
    let Ok(query_conn) = Connection::session().await else {
        return;
    };
    *CONTROL_CONN.lock() = Some(query_conn.clone());
    refresh_all(&query_conn, &service, &bus).await;

    let Ok(name_rule) = MatchRule::builder()
        .msg_type(ashpd::zbus::message::Type::Signal)
        .interface("org.freedesktop.DBus")
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.arg0ns("org.mpris.MediaPlayer2"))
        .map(|b| b.build())
    else {
        return;
    };
    let Ok(props_rule) = MatchRule::builder()
        .msg_type(ashpd::zbus::message::Type::Signal)
        .interface(DBUS_PROPS_IFACE)
        .and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.path(MPRIS_PATH))
        .map(|b| b.build())
    else {
        return;
    };

    let Ok(name_stream) = MessageStream::for_match_rule(name_rule, &signal_conn, Some(32)).await
    else {
        return;
    };
    let Ok(props_stream) = MessageStream::for_match_rule(props_rule, &signal_conn, Some(64)).await
    else {
        return;
    };

    let mut merged = futures::stream::select(name_stream, props_stream);
    while let Some(msg) = merged.next().await {
        if msg.is_err() {
            continue;
        }
        // Coalesce burst signals (e.g. PlaybackStatus + Metadata + artUrl) into one refresh.
        while merged.next().now_or_never().is_some() {}
        refresh_all(&query_conn, &service, &bus).await;
    }
}

async fn call_player_method(
    id: &str,
    method: &str,
    service: &Arc<NowPlayingService>,
    bus: &EventBus,
) -> Result<()> {
    let conn = session_control_conn().await?;
    if let Err(err) = conn
        .call_method(Some(id), MPRIS_PATH, Some(MPRIS_PLAYER_IFACE), method, &())
        .await
    {
        invalidate_control_conn();
        return Err(err.into());
    }
    // Follow up immediately so players with delayed PropertiesChanged still
    // flip their play/pause icon and metadata right away.
    tokio::time::sleep(Duration::from_millis(60)).await;
    refresh_all(&conn, service, bus).await;
    Ok(())
}

pub(super) async fn play_pause(
    id: &str,
    service: &Arc<NowPlayingService>,
    bus: &EventBus,
) -> Result<()> {
    call_player_method(id, "PlayPause", service, bus).await
}

pub(super) async fn next(id: &str, service: &Arc<NowPlayingService>, bus: &EventBus) -> Result<()> {
    call_player_method(id, "Next", service, bus).await
}

pub(super) async fn previous(
    id: &str,
    service: &Arc<NowPlayingService>,
    bus: &EventBus,
) -> Result<()> {
    call_player_method(id, "Previous", service, bus).await
}

pub(super) async fn set_volume(
    id: &str,
    volume: f64,
    service: &Arc<NowPlayingService>,
    bus: &EventBus,
) -> Result<()> {
    let conn = session_control_conn().await?;
    if let Err(err) = conn
        .call_method(
            Some(id),
            MPRIS_PATH,
            Some(DBUS_PROPS_IFACE),
            "Set",
            &(MPRIS_PLAYER_IFACE, "Volume", Value::F64(volume)),
        )
        .await
    {
        invalidate_control_conn();
        return Err(err.into());
    }
    tokio::time::sleep(Duration::from_millis(60)).await;
    refresh_all(&conn, service, bus).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(id: &str, identity: &str, kde_pid: Option<u32>) -> RawPlayer {
        RawPlayer {
            info: MediaPlayerInfo {
                id: id.into(),
                identity: identity.into(),
                title: "Song".into(),
                artist: "Artist".into(),
                album: String::new(),
                art_url: None,
                art_rev: 0,
                playing: true,
                volume_percent: Some(100),
                duration_secs: 180,
            },
            kde_pid,
        }
    }

    #[test]
    fn dedup_browser_players_drops_raw_instance_only_when_same_track_and_state() {
        let mut plasma = raw(PLASMA_BROWSER_ID, "Vivaldi", Some(2665));
        plasma.info.title = "Dancing In The Moonlight".into();
        let mut vivaldi = raw(
            "org.mpris.MediaPlayer2.vivaldi.instance2665",
            "Vivaldi",
            None,
        );
        vivaldi.info.title = "Dancing In The Moonlight | YouTube Music".into();
        let out = dedup_browser_players(vec![
            plasma,
            vivaldi,
            raw("org.mpris.MediaPlayer2.spotify", "Spotify", None),
        ]);
        let ids: Vec<&str> = out.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![PLASMA_BROWSER_ID, "org.mpris.MediaPlayer2.spotify"]
        );
    }

    #[test]
    fn dedup_browser_players_keeps_live_music_tab_when_plasma_stuck_on_paused_tab() {
        let mut plasma = raw(PLASMA_BROWSER_ID, "Vivaldi", Some(517118));
        plasma.info.title = "YouTube".into();
        plasma.info.playing = false;
        let mut vivaldi = raw(
            "org.mpris.MediaPlayer2.vivaldi.instance517118",
            "Vivaldi",
            None,
        );
        vivaldi.info.title = "Always Here | YouTube Music".into();
        vivaldi.info.playing = true;
        let out = dedup_browser_players(vec![plasma, vivaldi]);
        let ids: Vec<&str> = out.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                PLASMA_BROWSER_ID,
                "org.mpris.MediaPlayer2.vivaldi.instance517118"
            ]
        );
    }

    #[test]
    fn local_file_revision_changes_when_file_overwritten_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("art.jpg");
        std::fs::write(&file, b"first-image").unwrap();
        let url = format!("file://{}", file.display());
        let rev1 = local_file_revision(Some(&url));
        assert_ne!(rev1, 0);

        std::fs::write(&file, b"second-image-longer-bytes").unwrap();
        let rev2 = local_file_revision(Some(&url));
        assert_ne!(rev1, rev2);
        assert_eq!(local_file_revision(Some("https://example.com/a.jpg")), 0);
    }

    #[test]
    fn identity_cache_prunes_vanished_players() {
        let keep = "org.mpris.MediaPlayer2.spotify.test_keep";
        let gone = "org.mpris.MediaPlayer2.vlc.test_gone";
        cache_identity(keep, "Spotify");
        cache_identity(gone, "VLC");
        prune_identity_cache(&[keep.to_string()]);
        let cache = IDENTITY_CACHE.lock();
        assert_eq!(cache.get(keep).map(String::as_str), Some("Spotify"));
        assert!(!cache.contains_key(gone));
    }
}
