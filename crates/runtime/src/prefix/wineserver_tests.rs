use super::*;

#[cfg(unix)]
#[test]
fn socket_probe_detects_listening_unix_socket() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx");
    std::fs::create_dir_all(&prefix).unwrap();
    let sock = wineserver_socket_path_in(tmp.path(), &prefix, 1000).unwrap();
    assert!(!is_socket_live(&sock));
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    assert!(is_socket_live(&sock));
    drop(listener);
    let _ = std::fs::remove_file(&sock);
    assert!(!is_socket_live(&sock));
}

#[test]
fn proc_scan_matches_wineserver_by_prefix_and_pfx() {
    let tmp = tempfile::tempdir().unwrap();
    let proc = tmp.path().join("proc");
    let prefix = tmp.path().join("game-prefix");
    let pfx = prefix.join("pfx");
    let other = tmp.path().join("other-prefix");
    std::fs::create_dir_all(&pfx).unwrap();
    std::fs::create_dir_all(&other).unwrap();

    let mk = |pid: &str, comm: &str, wp: &Path| {
        let d = proc.join(pid);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
        std::fs::write(
            d.join("environ"),
            format!("HOME=/tmp\0WINEPREFIX={}/\0", wp.display()),
        )
        .unwrap();
    };
    mk("100", "wineserver", &pfx);
    mk("101", "wineserver64", &prefix);
    mk("102", "wineserver", &other);
    mk("103", "bash", &prefix);

    let mut pids = prefix_wineserver_pids_in(&proc, &prefix_dirs(&prefix));
    pids.sort();
    assert_eq!(pids, vec![100, 101]);
}
