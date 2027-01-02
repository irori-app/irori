use std::path::PathBuf;

use super::{local_path, local_path_expanding_home, parse_file_url_for_os};

#[test]
fn parses_windows_rfc8089_file_urls_with_drives_spaces_and_unicode() {
    assert_eq!(
        parse_file_url_for_os("file:///C:/Users/me/cover.jpg", true),
        Some(PathBuf::from(r"C:\Users\me\cover.jpg"))
    );
    assert_eq!(
        parse_file_url_for_os(
            "file:///C:/Users/My%20User/Game%20%231/caf%C3%A9%20cover.jpg",
            true
        ),
        Some(PathBuf::from(r"C:\Users\My User\Game #1\café cover.jpg"))
    );
    assert_eq!(
        parse_file_url_for_os("file://localhost/D:/Art/box.jpg", true),
        Some(PathBuf::from(r"D:\Art\box.jpg"))
    );
    assert_eq!(
        parse_file_url_for_os("file:///E|/Games/cover.png", true),
        Some(PathBuf::from(r"E:\Games\cover.png"))
    );
}

#[test]
fn parses_windows_legacy_unencoded_file_urls() {
    assert_eq!(
        parse_file_url_for_os(r"file://C:\Steam\appcache\cover.jpg", true),
        Some(PathBuf::from(r"C:\Steam\appcache\cover.jpg"))
    );
    assert_eq!(
        parse_file_url_for_os(r"file://C:\Steam\appcache\Game #1\cover.jpg", true),
        Some(PathBuf::from(r"C:\Steam\appcache\Game #1\cover.jpg"))
    );
}

#[test]
fn parses_unix_rfc8089_and_legacy_file_urls() {
    assert_eq!(
        parse_file_url_for_os("file:///home/me/my%20art/cover%20%231.jpg", false),
        Some(PathBuf::from("/home/me/my art/cover #1.jpg"))
    );
    assert_eq!(
        parse_file_url_for_os("file://localhost/home/me/cover.jpg", false),
        Some(PathBuf::from("/home/me/cover.jpg"))
    );
    assert_eq!(
        parse_file_url_for_os("file:///home/me/Game #1/cover.jpg", false),
        Some(PathBuf::from("/home/me/Game #1/cover.jpg"))
    );
}

#[test]
fn rejects_remote_unc_hosts_and_nul_bytes() {
    for url in [
        "file://evil/share/cover.jpg",
        "file:////evil/share/cover.jpg",
        r"file://\\evil\share\cover.jpg",
        "file://evil/share/cover #1.jpg",
        "file:///C:/bad%00.jpg",
        "file:///home/me/bad%00.jpg",
    ] {
        assert_eq!(
            parse_file_url_for_os(url, true),
            None,
            "windows must reject {url}"
        );
        assert_eq!(
            parse_file_url_for_os(url, false),
            None,
            "unix must reject {url}"
        );
    }
}

#[test]
fn local_path_filters_remote_schemes_and_keeps_absolute_paths() {
    assert_eq!(local_path(""), None);
    assert_eq!(local_path("https://cdn.example/cover.jpg"), None);
    assert_eq!(local_path("http://cdn.example/cover.jpg"), None);
    assert_eq!(local_path("data:image/png;base64,AAAA"), None);
    assert_eq!(local_path("relative/cover.jpg"), None);
    assert_eq!(
        local_path_expanding_home("https://cdn.example/cover.jpg"),
        None
    );
    assert_eq!(
        local_path_expanding_home("data:image/png;base64,AAAA"),
        None
    );
    #[cfg(unix)]
    assert_eq!(
        local_path("/tmp/my cover.jpg"),
        Some(PathBuf::from("/tmp/my cover.jpg"))
    );
}
