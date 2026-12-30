//! Help and feedback (Settings → About and the command palette): report a
//! problem on Irori's issue tracker with this computer's facts filled in,
//! suggest an idea or ask a question there too, and read the known issues.
//!
//! Each opens GitHub's new-issue form in the browser with its label and a
//! body to fill in; nothing is sent until the user submits it there. The
//! facts it fills in are the version, how Irori was installed, the system,
//! desktop and graphics: never a path, user/account name, or log.

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Task, Window};
use irori_core_io::crash::CrashSummary;
use irori_runtime::sysinfo::{self, SystemInfo};
use irori_services::DiagnosticEnv;
use irori_ui::i18n::t;

/// Irori's repository, whose issues take all three kinds of feedback.
pub const REPOSITORY: &str = "https://github.com/irori-app/irori";

/// Cap on the issue body placed in the URL query string.
const BODY_LIMIT: usize = 1500;

/// One way to reach the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feedback {
    Report,
    Idea,
    Question,
    KnownIssues,
}

impl Feedback {
    pub const ALL: [Feedback; 4] = [
        Feedback::Report,
        Feedback::Idea,
        Feedback::Question,
        Feedback::KnownIssues,
    ];

    const fn meta(self) -> (&'static str, &'static str, IconName, Option<&'static str>) {
        match self {
            Self::Report => (
                "settings.about.feedback.report",
                "settings.about.feedback.report_help",
                IconName::Bug,
                Some("bug"),
            ),
            Self::Idea => (
                "settings.about.feedback.idea",
                "settings.about.feedback.idea_help",
                IconName::Lightbulb,
                Some("enhancement"),
            ),
            Self::Question => (
                "settings.about.feedback.question",
                "settings.about.feedback.question_help",
                IconName::CircleQuestionMark,
                Some("question"),
            ),
            Self::KnownIssues => (
                "settings.about.feedback.known_issues",
                "settings.about.feedback.known_issues_help",
                IconName::ListChecks,
                None,
            ),
        }
    }

    pub fn label_key(self) -> &'static str {
        self.meta().0
    }

    pub fn help_key(self) -> &'static str {
        self.meta().1
    }

    pub fn icon(self) -> IconName {
        self.meta().2
    }

    pub fn label(self) -> Option<&'static str> {
        self.meta().3
    }

    pub fn url(self) -> String {
        match self {
            Self::Report => new_issue("bug", &report_template("")),
            Self::Idea => new_issue("enhancement", IDEA_BODY),
            Self::Question => new_issue("question", QUESTION_BODY),
            Self::KnownIssues => format!("{REPOSITORY}/issues"),
        }
    }
}

const IDEA_BODY: &str = "Kind: idea (enhancement)\n\n### What Irori could do\n\n\n\n\
                         ### Why it would help\n\n";

const QUESTION_BODY: &str = "Kind: question\n\n### Your question\n\n\n\n\
                             ### What you tried\n\n";

pub fn new_issue(label: &str, body: &str) -> String {
    new_issue_with_title(label, None, body)
}

fn new_issue_with_title(label: &str, title: Option<&str>, body: &str) -> String {
    let base = format!("{REPOSITORY}/issues/new");
    let Ok(mut url) = url::Url::parse(&base) else {
        return base;
    };
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("labels", label);
        if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
            pairs.append_pair("title", title);
        }
        pairs.append_pair("body", body);
    }
    url.into()
}

/// What a report says about this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportFacts {
    pub version: String,
    pub install: String,
    pub os: String,
    pub kernel: Option<String>,
    pub desktop: Option<String>,
    pub gpus: Vec<String>,
    pub vulkan: Option<bool>,
    pub device: Option<String>,
}

impl ReportFacts {
    /// The facts of this computer as `sysinfo` found them.
    pub fn new(info: &SystemInfo, install_format: &str) -> Self {
        let os =
            irori_services::env_info::format_os_display(&info.os.name, info.os.version.as_deref());
        let desktop = match (&info.desktop, &info.session_type) {
            (Some(d), Some(s)) => Some(format!("{d} ({s})")),
            (Some(d), None) => Some(d.clone()),
            (None, Some(s)) => Some(s.clone()),
            (None, None) => None,
        };
        let gpus = info
            .gpus
            .iter()
            .map(|g| {
                let mut name = [g.vendor_name.as_deref(), g.device_name.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ");
                if name.is_empty() {
                    name = format!("{}:{}", g.vendor_id, g.device_id);
                }
                match (&g.driver, &g.driver_version) {
                    (Some(d), Some(v)) => format!("{name} ({d} {v})"),
                    (Some(d), None) => format!("{name} ({d})"),
                    _ => name,
                }
            })
            .collect();
        let device = info.steam_deck.map(|(model, _)| {
            match model {
                sysinfo::SteamDeckModel::Lcd => "Steam Deck LCD",
                sysinfo::SteamDeckModel::Oled => "Steam Deck OLED",
            }
            .to_string()
        });
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            install: install_format.to_string(),
            os,
            kernel: (!info.os.kernel.is_empty()).then(|| info.os.kernel.clone()),
            desktop,
            gpus,
            vulkan: cfg!(target_os = "linux").then(|| info.vulkan.available()),
            device,
        }
    }
}

fn system_lines(facts: &ReportFacts) -> Vec<String> {
    let mut system = vec![
        format!("- Irori: {} ({})", facts.version, facts.install),
        format!("- System: {}", facts.os),
    ];
    for (label, val) in [
        ("Kernel", facts.kernel.as_deref()),
        ("Desktop", facts.desktop.as_deref()),
        ("Device", facts.device.as_deref()),
    ] {
        if let Some(v) = val {
            system.push(format!("- {label}: {v}"));
        }
    }
    system.extend(facts.gpus.iter().map(|gpu| format!("- GPU: {gpu}")));
    if let Some(vulkan) = facts.vulkan {
        let state = if vulkan { "available" } else { "not available" };
        system.push(format!("- Vulkan: {state}"));
    }
    system
}

fn fit_system_lines(system: Vec<String>, render: impl Fn(&str) -> String) -> String {
    let mut lines = String::new();
    for line in system {
        let mut candidate = lines.clone();
        candidate.push_str(&line);
        candidate.push('\n');
        if render(&candidate).len() > BODY_LIMIT {
            break;
        }
        lines = candidate;
    }
    render(&lines)
}

pub fn report_body(facts: &ReportFacts) -> String {
    fit_system_lines(system_lines(facts), report_template)
}

fn report_template(system: &str) -> String {
    format!(
        "Kind: problem report (bug)\n\n### What happened\n\n\n\n\
         ### Steps to reproduce\n\n1. \n\n### What you expected\n\n\n\n\
         ### System\n\n{system}\n\nLogs help: Settings → Logs shows them. Paste \
         the part around the problem, after removing anything private."
    )
}

pub fn report_url(facts: &ReportFacts) -> String {
    new_issue("bug", &report_body(facts))
}

fn single_line_excerpt(text: &str, max_chars: usize) -> String {
    let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = cleaned.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}

pub fn crash_issue_title(crash: &CrashSummary) -> String {
    let detail = crash
        .message
        .as_deref()
        .filter(|m| !m.trim().is_empty() && *m != "(no message)")
        .or_else(|| {
            crash
                .location
                .as_deref()
                .filter(|l| !l.trim().is_empty() && *l != "unknown")
        });
    match detail {
        Some(text) => format!("Crash: {}", single_line_excerpt(text, 80)),
        None => "Crash report".to_string(),
    }
}

fn crash_summary_block(crash: &CrashSummary) -> String {
    let parts: Vec<String> = [
        ("Message", crash.message.as_deref(), 200),
        ("Location", crash.location.as_deref(), 160),
        ("Thread", crash.thread.as_deref(), 80),
    ]
    .into_iter()
    .filter_map(|(k, v, lim)| Some(format!("- {k}: {}", single_line_excerpt(v?, lim))))
    .collect();
    if parts.is_empty() {
        "- Details: pasted below".to_string()
    } else {
        parts.join("\n")
    }
}

pub fn crash_report_body(facts: &ReportFacts, crash: &CrashSummary) -> String {
    let summary = crash_summary_block(crash);
    fit_system_lines(system_lines(facts), |system| {
        format!(
            "Kind: crash report (bug)\n\n### What happened\n\n\n\n\
             ### Crash summary\n\n{summary}\n\n\
             ### System\n\n{system}\n\
             ### Full crash report\n\n\
             Paste the crash report copied to your clipboard (or attach the file)."
        )
    })
}

pub fn crash_report_url(facts: &ReportFacts, crash: &CrashSummary) -> String {
    new_issue_with_title(
        "bug",
        Some(&crash_issue_title(crash)),
        &crash_report_body(facts, crash),
    )
}

pub fn open(feedback: Feedback, window: &mut Window, cx: &mut App) -> Task<()> {
    prepare(feedback, window, cx, |label, body, _, cx| {
        cx.open_url(&new_issue(label, &body))
    })
}

/// Prepare editable issue text locally. Only the caller chooses to open a draft.
pub fn prepare(
    feedback: Feedback,
    window: &mut Window,
    cx: &mut App,
    ready: impl FnOnce(&'static str, String, &mut Window, &mut App) + 'static,
) -> Task<()> {
    let Some(label) = feedback.label() else {
        cx.open_url(&feedback.url());
        return Task::ready(());
    };
    if feedback != Feedback::Report {
        let template = if feedback == Feedback::Idea {
            IDEA_BODY
        } else {
            QUESTION_BODY
        };
        ready(label, template.into(), window, cx);
        return Task::ready(());
    }
    let task = irori_ui::run(cx, async move {
        let info = sysinfo::get(false).await;
        let install_format =
            irori_core::task::spawn_blocking(|| DiagnosticEnv::current().install_format)
                .await
                .unwrap_or("manual install");
        anyhow::Ok(report_body(&ReportFacts::new(&info, install_format)))
    });
    window.spawn(cx, async move |cx| {
        let body = task.await;
        if let Err(error) = cx.update(|window, cx| match body {
            Ok(body) => ready(label, body, window, cx),
            Err(e) => window.push_notification(
                Notification::error(format!("{e:#}"))
                    .title(t("settings.about.feedback.report_failed")),
                cx,
            ),
        }) {
            tracing::warn!("Feedback window closed: {error:#}");
        }
    })
}

#[cfg(test)]
mod tests;
