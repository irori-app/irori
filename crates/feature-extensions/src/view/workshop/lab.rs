//! The CLI and Studio run the same fixtures, including when checking a built ZIP.
use super::*;
use serde_json::{Value, json};

const MODES: [(&str, &str); 4] = [
    ("normal", "settings.addons.slots.default_option"),
    ("empty", "settings.addons.workshop.empty"),
    ("unavailable", "addons.mix.missing"),
    ("denied", "settings.addons.workshop.denied"),
];
#[derive(Default, Clone)]
pub(super) struct Lab {
    mode: usize,
    event: Option<String>,
    files: [Option<PathBuf>; 2],
    preset: usize,
}

pub(super) struct Report {
    pub display: String,
    measurement: Sample,
    pub safe: String,
    pub archive: Option<std::sync::Arc<Vec<u8>>>,
}
impl Lab {
    pub(super) fn with_responses(&self, path: PathBuf) -> Self {
        let mut updated = self.clone();
        updated.files[1] = Some(path);
        updated
    }
    pub(super) fn run(&self, path: &Path) -> Result<Value> {
        let mut args = vec![
            "test".into(),
            path.to_str().context("select a UTF-8 project path")?.into(),
            "--json".into(),
            "--scenario".into(),
            MODES[self.mode].0.into(),
        ];
        if let Some(event) = &self.event {
            args.extend(["--event".into(), event.clone()]);
        }
        let mut files = self.files.clone();
        let _sample;
        if self.preset != 0 {
            _sample = tempfile::NamedTempFile::new()?;
            let input = match self.preset {
                1 | 2 => {
                    json!({"slot":"game_page_section","action_id":"reviews","game":{"runner":if self.preset==1 {"steam"}else{"gog"},"app_name":"123","title":"Aurora"}})
                }
                _ => json!({"slot":"sidebar_page","action_id":"explain"}),
            };
            serde_json::to_writer(_sample.as_file(), &input)?;
            files[0] = Some(_sample.path().to_owned());
        }
        for (opt, file) in ["--input", "--responses"].into_iter().zip(files) {
            if let Some(file) = file {
                args.extend([
                    opt.to_owned(),
                    file.to_str().context("use a UTF-8 filename")?.to_owned(),
                ]);
            }
        }
        let result = dx::run_ext_cli(&args)?;
        ensure!(!result.stdout.is_empty(), "{}", result.stderr);
        let data: Value = serde_json::from_str(&result.stdout)?;
        ensure!(
            result.exit_code == 0,
            "{}",
            data["error"].as_str().unwrap_or_default()
        );
        Ok(data)
    }
    pub(super) fn test(&self, path: &Path) -> Result<Report> {
        let data = self.run(path)?;
        let safe = sanitized(&data, MODES[self.mode].0);
        let check = |field: &str| match data[field].as_bool() {
            Some(true) => "✓",
            Some(false) => "×",
            None => "·",
        };
        let headline = data
            .pointer("/results/ui.action/node/children/0/value")
            .or_else(|| data.pointer("/results/feed.items/0/title"))
            .or_else(|| data.pointer("/results/ui.slot/label"))
            .or_else(|| data.pointer("/results/collection.filter/0/name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let display = format!(
            "{headline}   ✓  {} ms   /   ui.action {}   /   {} {}\n{}",
            data["elapsed_ms"],
            if data["action_called"] == true {
                check("action_returned")
            } else {
                "·"
            },
            t("settings.addons.workshop.expected"),
            check("expected"),
            serde_json::to_string_pretty(&data["results"])?
        );
        Ok(Report {
            display,
            measurement: Sample::from_report(&data),
            safe,
            archive: None,
        })
    }
    pub(super) fn test_matrix(&self, path: &Path) -> Result<Report> {
        let args = vec![
            "test".into(),
            path.to_str().context("select a UTF-8 project path")?.into(),
            "--matrix".into(),
            "--json".into(),
        ];
        let result = dx::run_ext_cli(&args)?;
        ensure!(!result.stdout.is_empty(), "{}", result.stderr);
        let data: Value = serde_json::from_str(&result.stdout)?;
        ensure!(
            result.exit_code == 0,
            "{}",
            data["error"].as_str().unwrap_or_default()
        );
        Ok(Report {
            display: serde_json::to_string_pretty(&data)?,
            measurement: Sample::from_report(&data),
            safe: sanitized(&data, "matrix"),
            archive: None,
        })
    }
    pub(super) fn pack(&self, dir: &Path, out: &Path) -> Result<Report> {
        ensure!(
            out.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("zip")),
            "choose a .zip file"
        );
        let parent = out
            .parent()
            .context("select a destination")?
            .canonicalize()?;
        ensure!(
            !parent.starts_with(dir.canonicalize()?),
            "save outside the project folder"
        );
        let temp = tempfile::Builder::new()
            .suffix(".zip")
            .tempfile_in(&parent)?;
        let result = dx::handle_ext_build_to(dir, Some(temp.path()))?;
        ensure!(result.exit_code == 0, "{}", result.stderr);
        let mut report = self.test(temp.path())?;
        use std::io::{Read as _, Seek as _};
        let mut checked = temp.as_file();
        checked.rewind()?;
        let limit = dx::MAX_EXT_ARCHIVE_UNPACKED_BYTES + 128 * 1024;
        let mut bytes = Vec::new();
        checked.take(limit + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= limit,
            "ZIP exceeds the extension size limit"
        );
        report.archive = Some(std::sync::Arc::new(bytes));
        temp.persist_noclobber(out)
            .context("choose a new ZIP name")?;
        report.display = format!("{}\n{}", out.display(), report.display);
        Ok(report)
    }
}

// Neither source strings nor hook payloads or local paths belong on the clipboard.
fn sanitized(data: &Value, mode: &str) -> String {
    let mut safe = json!({"api":1,"offline":true,"scenario":mode});
    for k in [
        "ok",
        "elapsed_ms",
        "action_called",
        "action_returned",
        "expected",
    ] {
        if matches!(data[k], Value::Bool(_) | Value::Null | Value::Number(_)) {
            safe[k] = data[k].clone();
        }
    }
    safe.to_string()
}

impl Studio {
    fn fixture(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.lab.files[i].take().is_some() {
            self.result = None;
            cx.notify();
            return;
        }
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(file) = paths.into_iter().next()
                && let Err(err) = this.update(cx, move |s, cx| {
                    if !s.busy {
                        if i == 0 {
                            s.lab.preset = 0;
                        }
                        s.lab.files[i] = Some(file);
                        s.result = None;
                        cx.notify();
                    }
                })
            {
                tracing::debug!("Studio closed: {err}");
            }
        })
        .detach();
    }
    pub(super) fn test_controls(&self, project: &Project, cx: &mut Context<Self>) -> AnyElement {
        let mut controls = h_flex().flex_wrap().gap_1();
        for (i, (_, key)) in MODES.into_iter().enumerate() {
            let b = Button::new(ElementId::Name(format!("case-{i}").into()))
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(t(key))
                .disabled(self.busy);
            let b = if self.lab.mode == i {
                b.primary()
            } else {
                b.ghost()
            };
            controls = controls.child(b.on_click(cx.listener(move |s, _, _, cx| {
                s.lab.mode = i;
                s.result = None;
                cx.notify();
            })));
        }
        let mut options = h_flex().gap_1().flex_wrap();
        for (i, event) in std::iter::once(None)
            .chain(project.events.iter().cloned().map(Some))
            .enumerate()
        {
            let label = event
                .clone()
                .unwrap_or_else(|| t("settings.addons.workshop.all").to_string());
            let b = Button::new(ElementId::Name(format!("event-{i}").into()))
                .small()
                .label(label)
                .disabled(self.busy);
            let b = if self.lab.event == event {
                b.outline()
            } else {
                b.ghost()
            };
            options = options.child(b.on_click(cx.listener(move |s, _, _, cx| {
                s.lab.event = event.clone();
                s.lab.preset = 0;
                s.lab.files[0] = None;
                s.result = None;
                cx.notify();
            })));
        }
        if self.lab.event.as_deref() == Some("ui.action") {
            for (preset, name) in [
                (1, "Steam · reviews"),
                (2, "GOG · reviews"),
                (3, "Pulse · explain"),
            ] {
                if (project.id == "irori.insights" && preset <= 2)
                    || (project.id == "irori.pulse" && preset == 3)
                {
                    let b = Button::new(name).small().label(name).disabled(self.busy);
                    let b = if self.lab.preset == preset {
                        b.primary()
                    } else {
                        b.outline()
                    };
                    options = options.child(b.on_click(cx.listener(move |s, _, _, cx| {
                        s.lab.preset = preset;
                        s.lab.files[0] = None;
                        s.result = None;
                        cx.notify();
                    })));
                }
            }
        }
        for (i, name) in ["input.json", "responses.json"].into_iter().enumerate() {
            let label = self.lab.files[i]
                .as_ref()
                .and_then(|f| f.file_name())
                .map_or_else(
                    || format!("+ {name}"),
                    |file| {
                        format!(
                            "× {}",
                            file.to_string_lossy().chars().take(24).collect::<String>()
                        )
                    },
                );
            options = options.child(
                Button::new(name)
                    .small()
                    .ghost()
                    .label(label)
                    .disabled(self.busy || (i == 0 && self.lab.event.is_none()))
                    .on_click(cx.listener(move |s, _, w, cx| s.fixture(i, w, cx))),
            );
        }
        let dir = project.path.clone();
        let matrix_dir = project.path.clone();
        let actions = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                CapsuleBtn::primary("project-test", t("settings.addons.workshop.test"))
                    .off(self.busy)
                    .on_press(cx.listener(move |s, _, w, cx| {
                        let path = dir.clone();
                        let lab = s.lab.clone();
                        s.work(move || lab.test(&path), w, cx);
                    })),
            )
            .child(
                CapsuleBtn::outline(
                    "project-test-matrix",
                    format!(
                        "{} · {}",
                        t("settings.addons.workshop.test"),
                        t("settings.addons.workshop.all")
                    )
                    .into(),
                )
                .off(self.busy)
                .on_press(cx.listener(move |s, _, w, cx| {
                    let path = matrix_dir.clone();
                    let lab = s.lab.clone();
                    s.work(move || lab.test_matrix(&path), w, cx);
                })),
            )
            .child(
                CapsuleBtn::outline("project-zip", t("settings.addons.workshop.zip"))
                    .off(self.busy)
                    .on_press(cx.listener(|s, _, w, cx| s.choose_path(true, w, cx))),
            );
        v_flex()
            .gap_1()
            .child(controls)
            .child(options)
            .child(actions)
            .into_any_element()
    }
}

#[derive(Debug, Default)]
struct Sample {
    elapsed: u64,
    bytes: u64,
    calls: u64,
    rss: Option<u64>,
    timings: Vec<(String, u64, u64)>,
}

impl Sample {
    fn from_report(data: &Value) -> Self {
        let info = &data["inspector"];
        let mut sample = Self {
            elapsed: data["elapsed_ms"].as_u64().unwrap_or_default(),
            calls: info["calls"].as_u64().unwrap_or_default(),
            bytes: info["script_bytes"].as_u64().unwrap_or_default(),
            ..Self::default()
        };
        for row in info["events"].as_array().into_iter().flatten().take(32) {
            let Some(key) = row["event"].as_str() else {
                continue;
            };
            sample.rss = sample.rss.max(row["worker_rss_kib"].as_u64());
            sample.timings.push((
                key.chars().take(48).collect(),
                row["elapsed_us"].as_u64().unwrap_or_default(),
                row["result_bytes"].as_u64().unwrap_or_default(),
            ));
        }
        sample
    }
}

impl Studio {
    pub(super) fn inspector(&self, res: &Result<Report>, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let Ok(report) = res else {
            let msg = res
                .as_ref()
                .err()
                .map(|e| format!("{e:#}"))
                .unwrap_or_default();
            let tip = if msg.contains("ermission") || msg.contains("denied") {
                "settings.addons.studio.inspect.access"
            } else if msg.contains("mock") || msg.contains("response") {
                "settings.addons.studio.inspect.fixture"
            } else if msg.contains("helper") || msg.contains("ext-host") {
                "settings.addons.studio.inspect.helper"
            } else {
                "settings.addons.studio.inspect.source"
            };
            return div()
                .text_sm()
                .whitespace_normal()
                .text_color(c.danger)
                .child(t(tip))
                .into_any_element();
        };
        let sample = &report.measurement;
        let mut strip = h_flex().flex_wrap().gap_2().items_center();
        let rss = sample
            .rss
            .map(|k| format!("{:.1} MiB", k as f64 / 1024.))
            .unwrap_or_else(|| "—".to_owned());
        for (key, value) in [
            (
                "settings.addons.studio.inspect.time",
                format!("{} ms", sample.elapsed),
            ),
            ("settings.addons.studio.inspect.memory", rss),
            (
                "settings.addons.studio.inspect.calls",
                sample.calls.to_string(),
            ),
            (
                "settings.addons.studio.inspect.script",
                format!("{} B", sample.bytes),
            ),
        ] {
            strip = strip.child(
                v_flex()
                    .flex_1()
                    .min_w(rems(5.))
                    .child(div().text_xs().text_color(c.muted).child(t(key)))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(value),
                    ),
            );
        }
        let mut panel = v_flex().w_full().gap_1().child(strip);
        for (hook, micros, bytes) in &sample.timings {
            panel = panel.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(hook.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(format!("{:.2} ms · {bytes} B", *micros as f64 / 1000.)),
                    ),
            );
        }
        panel.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn installation_preview_shows_only_fixture_titles_and_discards_arbitrary_keys() {
        let results = serde_json::json!({
            "collection.filter": [{"game_keys":["steam:3","steam:0","steam:999","private"]}],
            "unrelated": "/private"
        });
        let preview = super::super::fixture_summary(&results);
        assert!(preview.contains("Aurora") && preview.contains("Solstice"));
        assert!(!preview.contains("private") && !preview.contains("steam:"));
        assert!(!preview.contains("collection.filter"));
    }

    #[test]
    fn share_does_not_copy_names_paths_or_payloads() {
        let input = serde_json::json!({"id":"name","ok":true,"results":"/private","expected":"name","error":"name"});
        let safe = super::sanitized(&input, "normal");
        assert!(!safe.contains("name") && !safe.contains("private"));
    }
}

#[cfg(test)]
mod distribution {
    use super::*;
    #[test]
    #[ignore = "run alongside the packaged irori-ext-host helper"]
    fn studio_runs_every_pick_on_disk_and_from_the_zip() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/official");
        let temp = tempfile::tempdir().unwrap();
        let mut projects: Vec<_> = std::fs::read_dir(base)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect();
        projects.sort();
        assert!(projects.len() >= 20);
        for project in projects {
            let name = project.file_name().unwrap().to_str().unwrap();
            let zip = temp.path().join(format!("{name}.zip"));
            let lab = Lab::default();
            let before = lab.test(&project).unwrap();
            let result = lab.pack(&project, &zip).unwrap();
            assert!(result.archive.is_some());
            for sample in ["Demo", "80%"] {
                assert_eq!(
                    before.display.contains(sample),
                    result.display.contains(sample)
                );
            }
            assert!(!result.safe.contains(name));
            assert!(lab.pack(&project, &zip).is_err());
        }
    }
}
#[test]
fn inspector_uses_measured_fields_and_handles_missing_process_statistics() {
    let r = Sample::from_report(
        &json!({"elapsed_ms":44,"inspector":{"calls":5,"script_bytes":99,
        "events":[{"event":"ui.slot","worker_rss_kib":1820,"elapsed_us":19,"result_bytes":22},
        {"event":"ui.action","worker_rss_kib":null}]}}),
    );
    assert_eq!(
        (r.calls, r.elapsed, r.bytes, r.rss),
        (5, 44, 99, Some(1820))
    );
    assert_eq!(r.timings[0], ("ui.slot".into(), 19, 22));
    assert!(Sample::from_report(&Value::Null).rss.is_none());
}
