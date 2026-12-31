use super::*;

#[test]
fn malformed_payloads_are_rejected() {
    assert!(verify(b"bad", YAML_HASH).is_err());
    assert!(deb_data(b"!<arch>\ncorrupt").is_err());
    assert!(elf(&[0; 80], 2).is_err());
    assert!(member(&b"truncated"[..], "file", 4096).is_err());
}

#[test]
#[ignore = "requires verified release fixtures and a private session bus"]
fn release_server() {
    let root = std::path::PathBuf::from(std::env::var_os("IRORI_NEXT_FIXTURES").unwrap());
    let archive = fs::read(root.join("rc2.tar.gz")).unwrap();
    verify(
        &archive,
        "84824b820fcc7d286abb1423e56a13724dd2edf07b874c1845d13ba30c1bd3b5",
    )
    .unwrap();
    let tmp = tempfile::tempdir_in(root.clone()).unwrap();
    stage(
        &archive,
        &fs::read(root.join("yaml.deb")).unwrap(),
        tmp.path(),
    )
    .unwrap();
    probe(tmp.path(), None).unwrap();
}
