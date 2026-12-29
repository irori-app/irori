//! A sign-in replacement or default account switch invalidates outstanding
//! reads as well as fresh snapshots, even if the same SteamID comes back.

use super::*;
use irori_depot::test_server::{Resp, TestServer};

const FIRST: u64 = 76561197960265729;
const SECOND: u64 = FIRST + 1;

fn session(id: u64) -> Session {
    account::parse_login_input(&account::api_key_login_input(
        id,
        "0123456789abcdef0123456789abcdef",
    ))
    .unwrap()
}

#[tokio::test]
async fn default_account_switch_and_re_login_isolate_cached_and_pending_reads() {
    let server = TestServer::start(|req| {
        if req.path.starts_with("/ISteamUser/GetFriendList/") {
            return Resp::json(serde_json::json!({"friendslist": {"friends": []}}));
        }
        Resp::status(404)
    });
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(RwLock::new(AppSettings::default()));
    let source = settings.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(source.read().clone())),
        dir.path().to_path_buf(),
        &dir.path().join("irori"),
        Endpoints {
            api: server.base(),
            ..offline()
        },
    );
    store.set_test_session(Some(session(FIRST)));
    let mut second = store.primary_slot().unwrap();
    second.id = "2".into();
    second.session = session(SECOND);
    store.account_slots.write().push(second);

    let first = store.friends_identity().unwrap();
    assert_eq!(first.0, FIRST);
    store.friends(false).await.unwrap().unwrap();
    let mut pending = std::pin::pin!(store.friends(true));
    assert!(futures::poll!(pending.as_mut()).is_pending());
    settings
        .write()
        .store_default_accounts
        .insert(Runner::Steam.id().into(), SECOND.to_string());
    assert_eq!(store.friends_identity().unwrap().0, SECOND);
    store.friends(false).await.unwrap().unwrap();

    settings.write().store_default_accounts.clear();
    let again = store.friends_identity().unwrap();
    assert_eq!(again.0, FIRST);
    assert_ne!(again.1, first.1);
    let current = store.friends(false).await.unwrap().unwrap();
    assert!(pending.await.unwrap().is_none());
    assert_eq!(
        store.friends(false).await.unwrap().unwrap().read_at,
        current.read_at
    );
    assert_eq!(server.requests().len(), 4);

    store.set_test_session(Some(session(FIRST)));
    assert_ne!(store.friends_identity().unwrap(), again);
    store.friends(false).await.unwrap().unwrap();
    assert_eq!(server.requests().len(), 5);
}
