use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

#[test]
fn platform_tls_config_initializes() {
    assert!(
        platform_tls_config().is_some(),
        "platform TLS verifier should initialize on desktop hosts"
    );
}

#[tokio::test]
async fn no_redirect_client_returns_location_without_following() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = sock.read(&mut buf).await;
        let resp = "HTTP/1.1 301 Moved Permanently\r\nLocation: https://example.invalid/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        sock.write_all(resp.as_bytes()).await.unwrap();
    });

    let resp = no_redirect_client()
        .head(format!("http://{addr}/open/demo"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::MOVED_PERMANENTLY);
    assert_eq!(
        resp.headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("https://example.invalid/target")
    );
    server.await.unwrap();
}

#[tokio::test]
async fn download_client_passes_through_encoded_bodies_untouched() {
    // gzip("A" * 1000): 29 bytes on the wire, 1000 once decoded.
    // A misconfigured host may label game files Content-Encoding: gzip
    // even when `Accept-Encoding: identity` was asked for; the depot
    // budgets raw bytes, so decoding here would corrupt every plan.
    const GZIPPED: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 115, 116, 28, 5, 163, 96, 20, 12, 119, 0, 0, 1, 46, 160,
        81, 232, 3, 0, 0,
    ];
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let _ = sock.read(&mut buf).await;
        let mut resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            GZIPPED.len()
        )
        .into_bytes();
        resp.extend_from_slice(GZIPPED);
        sock.write_all(&resp).await.unwrap();
    });

    let body = download_client()
        .get(format!("http://{addr}/votv-a09n.zip"))
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(
        body.as_ref(),
        GZIPPED,
        "downloaded bytes must stay exactly as served"
    );
    server.await.unwrap();
}

#[test]
fn custom_builder_supports_tls_modes_headers_cookies_and_timeouts() {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::REFERER,
        reqwest::header::HeaderValue::from_static("https://example.invalid/"),
    );
    let client = builder()
        .user_agent(Some("CustomAgent/1.0"))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Some(Duration::from_secs(15)))
        .cookie_store(true)
        .default_headers(headers)
        .offline_aware(false)
        .tls(TlsMode::DangerAcceptInvalidCerts)
        .build();
    assert!(client.is_ok());

    let dl = download_builder()
        .read_timeout(Some(Duration::from_secs(30)))
        .build();
    assert!(dl.is_ok());

    let _ = client_with_timeout(Duration::from_secs(90));
}

struct FixedResolver {
    addr: SocketAddr,
    calls: Arc<AtomicUsize>,
}

impl reqwest::dns::Resolve for FixedResolver {
    fn resolve(&self, _name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let addr = self.addr;
        Box::pin(async move { Ok(Box::new(std::iter::once(addr)) as reqwest::dns::Addrs) })
    }
}

#[tokio::test]
async fn builder_dns_resolver_wires_custom_resolver() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = sock.read(&mut buf).await;
        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
        sock.write_all(resp.as_bytes()).await.unwrap();
    });

    let calls = Arc::new(AtomicUsize::new(0));
    let resolver = Arc::new(FixedResolver {
        addr,
        calls: Arc::clone(&calls),
    });
    let client = builder().dns_resolver(resolver).build().unwrap();
    let text = client
        .get(format!(
            "http://resolver-wired.invalid:{}/ping",
            addr.port()
        ))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(text, "ok");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    server.await.unwrap();
}

#[test]
fn global_ip_filter_rejects_local_private_and_mapped_addresses() {
    for non_global in [
        "0.0.0.0",
        "10.0.0.1",
        "100.64.0.1",
        "127.0.0.1",
        "169.254.169.254",
        "172.16.0.1",
        "192.0.0.1",
        "192.0.2.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.1",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::ffff:169.254.169.254",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "fec0::1",
        "ff02::1",
        "2001:db8::1",
        "64:ff9b::127.0.0.1",
    ] {
        let ip: IpAddr = non_global.parse().unwrap();
        assert!(!is_global_ip(ip), "{non_global} must not be global");
    }

    for global in [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.216.34",
        "2606:2800:220:1:248:1893:25c8:1946",
        "::ffff:93.184.216.34",
    ] {
        let ip: IpAddr = global.parse().unwrap();
        assert!(is_global_ip(ip), "{global} should be global");
    }
}

#[tokio::test]
async fn global_ip_resolver_blocks_loopback_and_localhost() {
    let resolver = global_ip_resolver();
    for host in ["localhost", "127.0.0.1"] {
        let name: reqwest::dns::Name = host.parse().unwrap();
        let res = resolver.resolve(name).await;
        assert!(res.is_err(), "{host} must be blocked by GlobalIpResolver");
    }
}
