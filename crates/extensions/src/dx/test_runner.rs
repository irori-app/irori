//! Local-only fixture runner. No Backend, user storage, account, real HTTP
//! client or consent store is constructed for the test session.
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core_io::process::CancellationToken;
use irori_helper_ipc::content_length_rpc::{RpcError, RpcRequest};
use serde_json::{Value, json};

use super::{
    ExtCliOutput, first_positional, flag_value, requested_permissions, validate,
    validate_extension_dir,
};
use crate::consent::load_extension_dir;
use crate::ext_host::{
    DEFAULT_SLOT_ID, ExtHostManager, ExtensionManifest, ReverseRpcContext, WorkerKey,
};
use crate::host_api::http::validate_declared_origin;
use crate::ui_slot::{
    UiSlotKind, validate_action_outcome_with_hosts, validate_slot_tree_with_hosts,
};

const DEFAULT_TIME: i64 = 1_735_689_600_000;
const MAX_FIXTURE: usize = 256 * 1024;
const CLOCK: &str = r#"(() => {
    const Original = Date;
    const time = __TIME__;
    const frozen = new Proxy(Original, {
        apply: () => new Original(time).toString(),
        construct: (target, args, ctor) => Reflect.construct(target, args.length ? args : [time], ctor),
        get: (target, key, receiver) => key === "now" ? () => time : Reflect.get(target, key, receiver)
    });
    globalThis.Date = frozen;
})();
"#;

fn make_test_host() -> ExtHostManager {
    match irori_helper_ipc::bin_locate::find_workspace_binary(
        "irori-ext-host",
        option_env!("CARGO_BIN_EXE_irori-ext-host"),
    ) {
        Ok(path) => ExtHostManager::with_binary_path(path),
        Err(_) => ExtHostManager::new(),
    }
}

pub(super) fn run(args: &[String]) -> Result<ExtCliOutput> {
    let json = args.iter().any(|arg| arg == "--json");
    if args.iter().any(|arg| arg == "--matrix") {
        return run_matrix(args, json);
    }
    let result = execute(args, make_test_host());
    let (exit_code, report) = match result {
        Ok(report) => (0, report),
        Err(err) => (1, json!({"ok":false,"error":format!("{err:#}")})),
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if json {
        stdout = format!("{}\n", serde_json::to_string_pretty(&report)?);
    } else if exit_code == 0 {
        stdout = format!(
            "{} (offline, {} ms)\nRequested permissions: {}\n",
            report["id"].as_str().unwrap_or_default(),
            report["elapsed_ms"],
            report["permissions"]
        );
        if let Some(events) = report["results"].as_object() {
            for (name, outcome) in events {
                stdout.push_str(&format!("{name}: {outcome}\n"));
            }
        }
    } else {
        stderr = format!(
            "irori ext test: {}\n",
            report["error"].as_str().unwrap_or_default()
        );
    }
    Ok(ExtCliOutput {
        exit_code,
        stdout,
        stderr,
    })
}

fn run_matrix(args: &[String], json_mode: bool) -> Result<ExtCliOutput> {
    let base: Vec<String> = args
        .iter()
        .filter(|a| !matches!(a.as_str(), "--matrix" | "--json"))
        .cloned()
        .collect();
    let started = std::time::Instant::now();
    let (mut scenarios, mut all_ok) = (serde_json::Map::new(), true);
    for mode in ["normal", "empty", "unavailable", "denied"] {
        let mut run_args = base.clone();
        run_args.extend(["--scenario".into(), mode.into()]);
        let entry = match execute(&run_args, make_test_host()) {
            Ok(report) => report,
            Err(err) => {
                all_ok = false;
                json!({ "ok": false, "error": format!("{err:#}") })
            }
        };
        scenarios.insert(mode.into(), entry);
    }
    let report = json!({
        "ok": all_ok,
        "matrix": true,
        "elapsed_ms": started.elapsed().as_millis(),
        "scenarios": scenarios
    });
    let stdout = if json_mode {
        format!("{}\n", serde_json::to_string_pretty(&report)?)
    } else {
        let lines = report["scenarios"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| format!("  {k}: {}\n", if v["ok"] == true { "ok" } else { "fail" }))
            .collect::<String>();
        format!(
            "Matrix test ({} ms): {}\n{lines}",
            report["elapsed_ms"],
            if all_ok { "PASS" } else { "FAIL" }
        )
    };
    Ok(ExtCliOutput {
        exit_code: i32::from(!all_ok),
        stdout,
        stderr: String::new(),
    })
}

fn read_fixture(file: &str) -> Result<Value> {
    let bytes = validate::read_regular_bounded(Path::new(file), MAX_FIXTURE)?;
    let v: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("{file}: expected a JSON object"))?;
    if !v.is_object() {
        bail!("{file}: provide a JSON object");
    }
    Ok(v)
}

fn execute(args: &[String], host: ExtHostManager) -> Result<Value> {
    let start = std::time::Instant::now();
    let flags = [
        "--event",
        "--input",
        "--now-ms",
        "--responses",
        "--scenario",
    ];
    let args: Vec<_> = args
        .iter()
        .filter(|a| a.as_str() != "--json")
        .cloned()
        .collect();
    for flag in flags {
        if args.iter().filter(|a| *a == flag).count() > 1 {
            bail!("{flag}: specify only one value");
        }
        if args.last().is_some_and(|s| s == flag)
            || flag_value(&args, flag).is_some_and(|v| v.starts_with("--"))
        {
            bail!("{flag}: supply a value after this option");
        }
    }
    let dir = first_positional(&args, &flags, "irori ext test").map_err(anyhow::Error::msg)?;
    // Only the explicit test command can execute a ZIP. Keep check and install passive.
    let _staging;
    let dir = if dir.is_file() {
        if !dir
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
        {
            bail!("ext test expects a project directory or a .zip archive");
        }
        _staging = tempfile::tempdir()?;
        let dest = _staging.path().join("project");
        crate::inventory::extract_extension_zip(&dir, &dest)?;
        dest
    } else {
        dir
    };
    let checked = validate_extension_dir(&dir, false);
    if !checked.is_ok() {
        bail!("{}", validate::format_human_ext_report(&checked));
    }
    let (manifest, bundle) = load_extension_dir(&dir)?;
    let now = flag_value(&args, "--now-ms")
        .map(|n| n.parse::<i64>())
        .transpose()
        .context("--now-ms: use an integer Unix timestamp in milliseconds")?
        .unwrap_or(DEFAULT_TIME);
    if now.unsigned_abs() > 8_640_000_000_000_000 {
        bail!("--now-ms: choose a valid JavaScript Date");
    }
    let events: Vec<_> = match flag_value(&args, "--event") {
        Some(name) => vec![name.as_str()],
        None => manifest.events.declared().collect(),
    };
    if events.is_empty() || events.contains(&"store.*") {
        bail!("extension.json events: choose an individual hook with --event NAME");
    }
    for event in &events {
        if !manifest.events.accepts(event) || !manifest.permits_event(event) {
            bail!(
                "extension.json events: {event} is unavailable. Check the subscription and the matching permission."
            );
        }
    }
    let mut input = flag_value(&args, "--input")
        .map(|f| read_fixture(f))
        .transpose()?;
    if input.is_some() && events.len() != 1 {
        bail!("--input: select one event with --event NAME");
    }
    let scenario = flag_value(&args, "--scenario").map_or("normal", String::as_str);
    if !matches!(scenario, "normal" | "empty" | "unavailable" | "denied") {
        bail!("--scenario: use normal, empty, unavailable or denied");
    }
    let mut built_in: Value = serde_json::from_str(include_str!(
        "../../../../examples/extensions/responses.json"
    ))?;
    built_in["https://example.org/covers.json"] =
        json!({"covers":["https://example.org/lantern.jpg"]});
    super::visual::insert_demo_response(&bundle, &mut built_in);
    let responses = flag_value(&args, "--responses")
        .map(|f| read_fixture(f))
        .transpose()?
        .unwrap_or(built_in);
    if scenario == "empty" && input.is_none() && events.as_slice() == ["collection.filter"] {
        input = Some(json!({"games":[]}));
    }
    let mode = scenario.to_owned();
    let responses = Arc::new(responses);
    let missing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let incomplete = missing.clone();
    let calls = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let count = Arc::clone(&calls);
    host.set_reverse_rpc_handler(Arc::new(move |ctx, request| {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let result = mock(&ctx, &request, &responses, &mode).map_err(|err| {
            if mode == "normal" {
                incomplete.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            RpcError {
                code: -32000,
                message: err.to_string(),
                data: None,
            }
        });
        Box::pin(async move { result })
    }));
    // Use indirect eval to preserve the bundle's own directive prologue.
    let compiled_bundle = super::compile_extension_source(&manifest.entry, &bundle)?;
    let visual = super::visual::generated(&compiled_bundle);
    let empty = scenario == "empty";
    let source = format!(
        "{}(0,eval)({});",
        CLOCK.replace("__TIME__", &now.to_string()),
        serde_json::to_string(&compiled_bundle)?
    );
    host.register_extension(DEFAULT_SLOT_ID, manifest.clone(), source);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (results, measurements) = rt.block_on(async {
        let result = exercise(&host, &manifest, &events, input, visual, empty).await;
        host.shutdown().await;
        result
    })?;
    if missing.load(std::sync::atomic::Ordering::Relaxed) {
        bail!(
            "Incomplete scenario. Supply mock responses with --responses or select a failure scenario."
        );
    }
    let outcome = results.get("ui.action");
    let exercised = outcome.is_some_and(|v| !v.is_null());
    let expected = if scenario == "normal"
        && flag_value(&args, "--input").is_none()
        && flag_value(&args, "--responses").is_none()
    {
        match example_id(&manifest.id).as_ref() {
            "irori.insights" if outcome.is_some() => {
                Some(results.pointer("/ui.action/node/children/0/value") == Some(&json!("80%")))
            }
            "irori.community" if results.get("feed.items").is_some() => {
                Some(results.pointer("/feed.items/0/title") == Some(&json!("Demo")))
            }
            _ => None,
        }
    } else {
        None
    };
    if expected == Some(false) {
        bail!("Sample output did not match. Check the requested event and its response.");
    }
    Ok(
        json!({"ok":true,"id":manifest.id,"now_ms":now,"elapsed_ms":start.elapsed().as_millis(),"scenario":scenario,"action_called":outcome.is_some(),"action_returned":exercised,"expected":expected,
        "inspector":{"calls":calls.load(std::sync::atomic::Ordering::Relaxed), "script_bytes":bundle.len(),"events":measurements},
        "permissions":requested_permissions(&manifest.permissions)?, "results":results}),
    )
}

fn mock(
    ctx: &ReverseRpcContext,
    req: &RpcRequest,
    responses: &Value,
    scenario: &str,
) -> Result<Value> {
    match req.method.as_str() {
        "host.ping" => Ok(json!({"ok":true,"ext_id":ctx.key.ext_id,"slot_id":ctx.key.slot_id})),
        "host.http.fetch" => {
            let url = req.params["url"]
                .as_str()
                .context("host.http.fetch requires url")?;
            validate_declared_origin(&ctx.manifest.permissions.hosts, url)
                .map_err(|err| anyhow::anyhow!("permissions.hosts: {err}"))?;
            match scenario {
                "denied" => bail!("Simulated permission denied"),
                "unavailable" => return Ok(json!({"status":503,"headers":{},"body":"{}"})),
                "empty" => return Ok(json!({"status":200,"headers":{},"body":"[]"})),
                _ => {}
            }
            let body = responses
                .get(url)
                .context("missing mock. Use --responses with a URL to JSON body map")?;
            Ok(
                json!({"status":200,"headers":{"content-type":"application/json"},"body":body.to_string()}),
            )
        }
        "host.peers.status" => {
            let peer = req.params["peer"].as_str().context("peer required")?;
            if !ctx
                .manifest
                .permissions
                .peers
                .iter()
                .any(|entry| entry.split_once('@').is_some_and(|(id, _)| id == peer))
            {
                bail!("undeclared peer");
            }
            Ok(json!({"state":"unavailable"}))
        }
        "host.data.set"
        | "host.data.set_game"
        | "host.data.set_many"
        | "host.data.publish_list"
            if !ctx.manifest.permissions.data.is_empty() =>
        {
            Ok(json!({"ok":true}))
        }
        "host.data.read" => Ok(if scenario == "empty" {
            Value::Null
        } else {
            json!(75)
        }),
        "host.kv.get" | "host.settings.get" | "host.settings.get_secret" => {
            Ok(json!({"value":null}))
        }
        "host.kv.set" | "host.kv.delete" => Ok(json!({"ok":true})),
        "host.kv.list" => Ok(json!({"keys":[]})),
        "host.secrets.has" => Ok(json!({"has":false})),
        "host.settings.all" => Ok(json!({"values":{}})),
        "host.achievements.get_set" => Ok(json!({"items":[]})),
        "host.achievements.set_set" => Ok(json!({"count":3})),
        "host.achievements.update_live" => Ok(json!({"updated":1,"announced":1})),
        "host.library.query" => {
            let items = if scenario == "empty" {
                json!([])
            } else {
                json!([{"key":"steam:440","title":"TF2","playtime_mins":15,"is_installed":true}])
            };
            Ok(json!({"total":items.as_array().map_or(0, Vec::len),"items":items}))
        }
        "host.library.apply_batch" => Ok(json!({"applied":1,"undo_id":"u-mock"})),
        "host.library.undo" => Ok(json!({"undone":true,"label":"mock"})),
        "host.library.undo_list" => Ok(json!({"entries":[]})),
        "host.smart_categories.create" => Ok(json!({"id":"smart-mock"})),
        "host.emulators.list" => Ok(
            json!({"items":[{"id":"snes9x","name":"Snes9x","systems":["snes"],"installed":true}]}),
        ),
        "host.ext.capabilities" => {
            Ok(json!({"version":"1.0.0","data":["momentum"],"commands":["refresh"]}))
        }
        "host.ext.run" => Ok(json!({"ok":true})),
        "host.http.local" => {
            Ok(json!({"status":200,"headers":{"content-type":"text/html"},"body":""}))
        }
        method if crate::host_api::library::authorized(&ctx.manifest.permissions, method) => {
            crate::host_api::library::fixture(method, &req.params, scenario)
        }
        _ => bail!(
            "{} is unavailable in offline tests. No credentials, storage or network are connected.",
            req.method
        ),
    }
}

async fn exercise(
    host: &ExtHostManager,
    manifest: &ExtensionManifest,
    events: &[&str],
    input: Option<Value>,
    visual: bool,
    empty: bool,
) -> Result<(Value, Vec<Value>)> {
    let mut metrics = Vec::with_capacity(events.len());
    let key = WorkerKey::default_slot(&manifest.id);
    let mut output = serde_json::Map::new();
    let samples: Vec<Value> =
        serde_json::from_str(SAMPLES).context("read bundled hook fixtures")?;
    for &event in events {
        let payload = input.clone().unwrap_or_else(|| match event {
            "collection.filter" if empty => json!({"games":[]}),
            "collection.filter"
                if visual
                    || matches!(
                        example_id(&manifest.id).as_ref(),
                        "irori.backlog" | "irori.pulse"
                    ) =>
            {
                super::visual::fixture()
            }
            _ => sample(&samples, event, manifest),
        });
        let slot = if matches!(event, "ui.slot" | "ui.action") {
            Some(
                serde_json::from_value::<UiSlotKind>(payload["slot"].clone())
                    .context("input.slot: use a declared UI slot")?,
            )
        } else {
            None
        };
        if let Some(kind) = &slot {
            let slot_name = kind.as_str();
            if !manifest
                .permissions
                .ui_slots
                .iter()
                .any(|key| key == slot_name.as_ref())
            {
                bail!("input.slot: slot is missing from permissions.ui_slots");
            }
            if event == "ui.action" {
                if !kind.is_interactive() || !manifest.events.accepts("ui.slot") {
                    bail!("ui.action needs ui.slot and a game page, sidebar, or named slot button");
                }
                crate::ui_slot::validate_action_id(
                    payload
                        .get("action_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                )?;
            }
        }
        let timeout = samples
            .iter()
            .find(|row| row["key"] == event)
            .and_then(|row| row["ms"].as_u64())
            .unwrap_or(2_000);
        let slot_str = slot.as_ref().map(UiSlotKind::as_str);
        let started = std::time::Instant::now();
        let value = host.invoke_hook_for_slot(&key,event,payload,slot_str.as_deref(),Some(timeout),CancellationToken::new())
            .await.with_context(||format!("{} {event}: check registerHook, fixture data and the installed irori-ext-host helper",manifest.entry))?;
        if event == "ui.surface" && !value.is_null() {
            crate::ui_slot::surface::parse_surface_frame(
                &manifest.id,
                "test",
                value.clone(),
                &manifest.permissions.hosts,
            )?;
        }
        if let Some(slot) = slot
            && !value.is_null()
        {
            if event == "ui.action" {
                validate_action_outcome_with_hosts(
                    &slot,
                    &serde_json::from_value(value.clone())
                        .context("ui.action: return an action outcome")?,
                    &manifest.permissions.hosts,
                )?;
            } else {
                let root = value.get("root").unwrap_or(&value);
                validate_slot_tree_with_hosts(
                    &slot,
                    &serde_json::from_value(root.clone())
                        .context("ui.slot: return a valid UI node")?,
                    &manifest.permissions.hosts,
                )?;
            }
        }
        let duration = started.elapsed().as_micros();
        metrics.push(json!({"event":event,"elapsed_us":duration,"result_bytes":serde_json::to_vec(&value)?.len(),
            "worker_rss_kib":host.test_worker_rss_kib(&key)}));
        output.insert(event.to_owned(), value);
    }
    Ok((Value::Object(output), metrics))
}

const SAMPLES: &str = include_str!("../../fixtures/hooks.json");

// A starter copy uses the same synthetic inputs as its catalog counterpart.
// This mapping applies only to offline test data, never to grants or worker IDs.
fn example_id(id: &str) -> std::borrow::Cow<'_, str> {
    match id.strip_prefix("community.example.") {
        Some(slug) => format!("irori.{slug}").into(),
        None => id.into(),
    }
}

fn sample(samples: &[Value], event: &str, m: &ExtensionManifest) -> Value {
    if event == "ui.action" && example_id(&m.id) == "irori.insights" {
        return json!({"slot":"game_page_section","action_id":"reviews","game":{"runner":"steam","app_name":"123","title":"Lantern Trail"}});
    }
    let mut input = samples
        .iter()
        .find(|sample| sample.get("key").and_then(Value::as_str) == Some(event))
        .and_then(|sample| sample.get("input"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    if matches!(event, "ui.slot" | "ui.action") {
        let slots = &m.permissions.ui_slots;
        let slot = if event == "ui.action" {
            slots.iter().find(|s| {
                matches!(s.as_str(), "game_page_section" | "sidebar_page") || s.starts_with("slot:")
            })
        } else {
            slots.first()
        }
        .map(String::as_str);
        if matches!(slot, Some("sidebar_page" | "bigpicture_shelf")) {
            input = json!({"slot":slot,"os":"linux"});
            if event == "ui.action" {
                input["action_id"] = json!(if example_id(&m.id) == "irori.pulse" {
                    "explain"
                } else {
                    "refresh"
                });
            }
        } else {
            input["slot"] = json!(slot);
        }
    }
    input
}

#[cfg(test)]
#[path = "test_runner_tests.rs"]
mod tests;
