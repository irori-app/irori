use super::*;

fn facts() -> ReportFacts {
    ReportFacts {
        version: "1.2.0".into(),
        install: "Flatpak".into(),
        os: "Fedora Linux 41".into(),
        kernel: Some("6.11.4".into()),
        desktop: Some("GNOME (wayland)".into()),
        gpus: vec!["AMD Radeon RX 6800 (amdgpu)".into()],
        vulkan: Some(true),
        device: None,
    }
}

#[test]
fn a_report_asks_the_three_questions_then_says_the_system() {
    let body = report_body(&facts());
    let asks = ["### What happened", "### Steps", "### What you expected"];
    let mut last = 0;
    for heading in asks.iter().chain(&["### System"]) {
        let at = body.find(heading).expect(heading);
        assert!(at >= last, "{heading} out of order");
        last = at;
    }
    assert!(body.contains("- Irori: 1.2.0 (Flatpak)"));
    assert!(body.contains("- Desktop: GNOME (wayland)"));
    assert!(body.contains("- GPU: AMD Radeon RX 6800 (amdgpu)"));
    assert!(body.contains("- Vulkan: available"));
}

#[test]
fn a_long_system_is_cut_at_a_line_within_the_limit() {
    let mut many = facts();
    many.gpus = (0..200).map(|i| format!("GPU number {i}")).collect();
    let body = report_body(&many);
    assert!(body.len() <= BODY_LIMIT);
    assert!(body.contains("- GPU: GPU number 0\n"));
    assert!(!body.contains("GPU number 199"));
    assert!(body.ends_with("anything private."));
}

#[test]
fn the_report_address_carries_the_body_encoded() {
    let url = report_url(&facts());
    assert!(url.starts_with("https://github.com/irori-app/irori/issues/new?"));
    let parsed = url::Url::parse(&url).unwrap();
    let body = parsed
        .query_pairs()
        .find(|(k, _)| k == "body")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    assert_eq!(body, report_body(&facts()));
    assert!(!url.contains(' '), "spaces are encoded");
}

#[test]
fn the_packagers_own_words_stay_out_and_manual_formats_are_specific() {
    use irori_services::{InstallKind, SelfUpdateChannel, install_format_label};
    let words = install_format_label(
        &InstallKind::Packaged("/home/me/secret".into()),
        None,
        false,
    );
    assert_eq!(words, "distribution package");
    assert_eq!(
        install_format_label(
            &InstallKind::Manual,
            Some(SelfUpdateChannel::AppImage),
            false
        ),
        "AppImage"
    );
    assert_eq!(
        install_format_label(
            &InstallKind::Manual,
            Some(SelfUpdateChannel::WindowsSetup),
            false
        ),
        "Windows setup (.exe)"
    );
    assert_eq!(
        install_format_label(
            &InstallKind::Manual,
            Some(SelfUpdateChannel::WindowsPortable),
            true
        ),
        "Windows portable (.zip)"
    );
}

#[test]
fn every_way_has_an_address_on_the_repository() {
    for way in Feedback::ALL {
        assert!(way.url().starts_with(REPOSITORY), "{way:?}");
        assert!(!way.url().contains("discussions"), "{way:?}");
    }
}

fn query(url: &str, key: &str) -> Option<String> {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

#[test]
fn ideas_and_questions_are_labelled_issues_that_say_their_kind() {
    for (way, label, kind) in [
        (Feedback::Idea, "enhancement", "Kind: idea"),
        (Feedback::Question, "question", "Kind: question"),
        (Feedback::Report, "bug", "Kind: problem report"),
    ] {
        let url = way.url();
        assert!(
            url.starts_with(&format!("{REPOSITORY}/issues/new?")),
            "{way:?}"
        );
        assert_eq!(query(&url, "labels").as_deref(), Some(label));
        assert_eq!(way.label(), Some(label));
        // The label applies only for triagers; the body says it anyway.
        assert!(query(&url, "body").unwrap().starts_with(kind), "{way:?}");
    }
    let report = report_url(&facts());
    assert_eq!(query(&report, "labels").as_deref(), Some("bug"));
    let body = query(&report, "body").unwrap();
    assert!(body.starts_with("Kind: problem report"));
    assert!(body.contains("- Irori: 1.2.0 (Flatpak)"));
    assert_eq!(Feedback::KnownIssues.label(), None);
}

#[test]
fn crash_report_url_includes_bounded_title_and_summary() {
    let crash = CrashSummary {
        version: Some("1.2.0".into()),
        os: Some("linux x86_64".into()),
        thread: Some("main".into()),
        location: Some("~/src/inline_flow.rs:42:5".into()),
        message: Some("index out of bounds\nwith newline".into()),
        ..Default::default()
    };
    let mut many = facts();
    many.gpus = (0..200).map(|i| format!("GPU number {i}")).collect();
    let body = crash_report_body(&many, &crash);
    assert!(body.len() <= BODY_LIMIT);
    assert!(body.contains("### Crash summary"));
    assert!(body.contains("index out of bounds with newline"));

    let url = crash_report_url(&facts(), &crash);
    assert!(url.starts_with(&format!("{REPOSITORY}/issues/new?")));
    assert_eq!(query(&url, "labels").as_deref(), Some("bug"));
    assert_eq!(
        query(&url, "title").as_deref(),
        Some("Crash: index out of bounds with newline")
    );
    assert!(
        query(&url, "body")
            .unwrap()
            .contains("- Irori: 1.2.0 (Flatpak)")
    );
}
