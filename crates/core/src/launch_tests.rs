use super::*;

#[test]
fn classifies_installer_exit_codes() {
    assert_eq!(
        classify_installer_exit(Some(0)),
        Some(PrepareStepOutcome::Installed)
    );
    assert_eq!(
        classify_installer_exit(Some(3010)),
        Some(PrepareStepOutcome::Installed)
    );
    assert_eq!(
        classify_installer_exit(Some(1641)),
        Some(PrepareStepOutcome::Installed)
    );
    assert_eq!(
        classify_installer_exit(Some(1638)),
        Some(PrepareStepOutcome::AlreadyDone)
    );
    assert_eq!(classify_installer_exit(Some(1)), None);
    assert_eq!(classify_installer_exit(None), None);
}

#[test]
fn prepare_report_tracks_failures_and_skipped_interactive() {
    let mut report = PrepareReport::default();
    report.push("VC++ 2022", PrepareStepOutcome::Installed);
    assert!(!report.has_failures());
    assert!(!report.skipped_interactive());

    report.push_interactive_skipped("EA App", "interactive installer skipped in background");
    assert!(report.skipped_interactive());
    assert!(!report.has_failures());

    report.push(
        "DirectX",
        PrepareStepOutcome::Failed {
            reason: "exit 1".into(),
        },
    );
    assert!(report.has_failures());
    assert_eq!(report.failed_steps().count(), 1);
}

#[test]
fn sandbox_unavailable_extracts_windows_and_linux_problems_through_context() {
    let cases = [
        SandboxProblem::NotProvisioned,
        SandboxProblem::CredentialsMissing,
        SandboxProblem::ProvisionFailed {
            detail: "access denied".into(),
        },
        SandboxProblem::ExternalLauncher {
            detail: "shortcut.lnk".into(),
        },
        SandboxProblem::Missing,
        SandboxProblem::Unsupported,
    ];
    for problem in cases {
        assert!(!problem.message().is_empty());
        let err = anyhow::Error::from(SandboxUnavailable {
            problem: problem.clone(),
        })
        .context("wrapping launch error");
        let found = SandboxUnavailable::of(&err).expect("downcasts through context");
        assert_eq!(found.problem, problem);
    }
}

#[test]
fn external_launcher_problem_formats_detail_and_guidance() {
    let msg = SandboxProblem::ExternalLauncher {
        detail: "game.lnk".into(),
    }
    .message();
    assert!(msg.contains("game.lnk"));
    assert!(msg.contains("without the sandbox"));
    assert!(msg.contains(".exe"));
}
