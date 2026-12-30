use super::*;

#[test]
fn reads_the_outputs_pactl_lists() {
    let json = r#"[
        {"index": 54, "name": "alsa_output.pci-0000_00_1f.3.analog-stereo",
         "description": "Built-in Audio Analog Stereo", "state": "RUNNING"},
        {"index": 61, "name": "bluez_output.AA_BB.1", "description": "  Headphones "},
        {"index": 70, "name": "virtual", "description": ""},
        {"index": 43, "name": "raop_sink.Mac.local", "description": "(null)",
         "properties": {"node.nick": "Living room"}},
        {"index": 71}
    ]"#;
    let outputs = parse_sinks_json(json, "bluez_output.AA_BB.1\n").unwrap();
    assert_eq!(outputs.len(), 4);
    assert_eq!(outputs[3].name, "Living room", "PipeWire's (null)");
    assert_eq!(outputs[0].name, "Built-in Audio Analog Stereo");
    assert!(!outputs[0].current);
    assert_eq!(outputs[1].name, "Headphones");
    assert!(outputs[1].current);
    assert_eq!(outputs[2].name, "virtual", "no description: its name");
    assert!(parse_sinks_json("Sink #54", "x").is_none());
    let short = "43\traop_sink.Mac\tPipeWire\ts16le 2ch 44100Hz\tSUSPENDED\n\
57\talsa_output.pci\tPipeWire\tfloat32le 2ch 48000Hz\tRUNNING\n";
    let outputs = parse_sinks_short(short, "alsa_output.pci");
    assert_eq!(outputs.len(), 2);
    assert!(outputs[1].current && !outputs[0].current);
}

const JSON: &str = r#"[
  {"index": 42, "driver": "PipeWire", "mute": false,
   "volume": {"front-left": {"value": 39322, "value_percent": "60%", "db": "-13.31 dB"},
              "front-right": {"value": 45875, "value_percent": "70%", "db": "-9.29 dB"}},
   "properties": {"application.name": "Game.exe", "application.process.id": "1234",
                  "pipewire.sec.pid": 98765}},
  {"index": 7, "mute": true,
   "volume": {"mono": {"value": 65536, "value_percent": "100%", "db": "0.00 dB"}},
   "properties": {"application.name": "Firefox", "application.process.id": "555"}}
]"#;

const TEXT: &str = "Sink Input #42
	Driver: PipeWire
	Sink: 50
	Mute: no
	Volume: front-left: 39322 /  60% / -13.31 dB,   front-right: 45875 /  70% / -9.29 dB
	        balance 0.10
	Properties:
		application.name = \"Game.exe\"
		application.process.id = \"1234\"
		pipewire.sec.pid = \"98765\"

Sink Input #7
	Mute: yes
	Volume: mono: 65536 / 100% / 0.00 dB
	Properties:
		application.process.id = \"555\"
";

#[test]
fn reads_streams_from_json_and_text_alike() {
    let json = parse_sink_inputs_json(JSON).unwrap();
    let text = parse_sink_inputs_text(TEXT);
    assert_eq!(json, text);
    assert_eq!(json.len(), 2);
    assert_eq!(json[0].index, 42);
    assert_eq!(json[0].pids, [1234, 98765]);
    assert_eq!(
        json[0].volume,
        Volume {
            percent: 65,
            muted: false
        }
    );
    assert_eq!(json[1].pids, [555]);
    assert!(json[1].volume.muted);
    assert_eq!(parse_sink_inputs_json("Sink Input #1"), None);
    assert!(parse_sink_inputs_text("").is_empty());
}

#[test]
fn reads_the_system_volume_and_mute() {
    let out = "Volume: front-left: 26214 /  40% / -23.88 dB,   front-right: 26214 /  40% / -23.88 dB\n        balance 0.00\n";
    assert_eq!(parse_sink_volume(out), Some(40));
    assert_eq!(parse_sink_volume("nothing"), None);
    assert_eq!(parse_mute("Mute: yes\n"), Some(true));
    assert_eq!(parse_mute("Mute: no"), Some(false));
    assert_eq!(parse_mute(""), None);
}

#[test]
fn reads_parent_and_group_past_odd_command_names() {
    let stat = "4242 (Game (x64).exe) S 4200 4100 4100 0 -1 4194304 1 0 0 0";
    assert_eq!(parse_stat(stat), Some((4200, 4100)));
    assert_eq!(parse_stat("garbage"), None);
}

#[test]
fn finds_the_games_streams_by_group_or_ancestry() {
    // 100 is the process Irori started (its group); 200 is wineserver's
    // child that left the group; 300 belongs to another program.
    let procs: HashMap<u32, (u32, u32)> = [
        (100, (1, 100)),
        (110, (100, 100)),
        (150, (1, 100)),
        (200, (110, 200)),
        (300, (1, 300)),
        (400, (400, 400)),
    ]
    .into_iter()
    .collect();
    assert!(belongs_to(100, 100, &procs));
    assert!(belongs_to(150, 100, &procs), "same group, reparented");
    assert!(belongs_to(200, 100, &procs), "descendant in a new group");
    assert!(!belongs_to(300, 100, &procs));
    assert!(!belongs_to(400, 100, &procs), "its own parent");
    assert!(!belongs_to(999, 100, &procs), "unknown");

    let stream = |index, pids: &[u32], percent, muted| SinkInput {
        index,
        client: None,
        pids: pids.to_vec(),
        volume: Volume { percent, muted },
    };
    let inputs = [
        stream(1, &[200], 80, true),
        stream(2, &[300], 50, false),
        // Seen through a PID namespace: the server's pid matches.
        stream(3, &[5, 150], 40, true),
    ];
    let mine = game_streams(&inputs, 100, &procs);
    assert_eq!(mine.iter().map(|s| s.index).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(
        combined(&mine),
        Some(Volume {
            percent: 80,
            muted: true
        })
    );
    assert_eq!(combined(&[]), None);
}

#[test]
fn volume_steps_stay_in_range() {
    assert_eq!(stepped(50, VOLUME_STEP), 55);
    assert_eq!(stepped(3, -VOLUME_STEP), 0);
    assert_eq!(stepped(98, VOLUME_STEP), MAX_VOLUME);
    assert_eq!(stepped(120, -VOLUME_STEP), MAX_VOLUME);
}

#[test]
fn windows_sessions_follow_the_games_process_tree() {
    let proc = |pid, parent: Option<u32>, start| Proc { pid, parent, start };
    // The session began at 1000. 10 is the launcher Irori started; 20, the
    // game, came from a step (15) that already exited, so nothing names
    // it any more. 40 reused the id of an older process and names 10 as
    // its parent, but started before the session; 50 is unrelated.
    let table = [
        proc(10, Some(1), 1000),
        proc(20, Some(15), 1002),
        proc(30, Some(20), 1003),
        proc(40, Some(10), 900),
        proc(50, Some(2), 1001),
    ];
    let pids = session_pids(&table, 10, 1000);
    assert_eq!(pids, HashSet::from([10]));

    // 15 still runs: the chain through it is found.
    let table = [
        proc(15, Some(10), 1001),
        proc(20, Some(15), 1002),
        proc(30, Some(20), 1003),
    ];
    assert_eq!(session_pids(&table, 10, 1000), HashSet::from([15, 20, 30]));

    // The id Irori started now belongs to an older program.
    let table = [proc(10, Some(1), 500), proc(11, Some(10), 600)];
    assert!(session_pids(&table, 10, 1000).is_empty());

    // The game's sessions as one volume.
    let v = |percent, muted| Volume { percent, muted };
    assert_eq!(combine([v(30, true), v(70, false)]), Some(v(70, false)));
    assert_eq!(combine([v(30, true), v(20, true)]), Some(v(30, true)));
    assert_eq!(combine([]), None);
    assert_eq!(level_percent(0.456), 46);
    assert_eq!(level_percent(1.5), 100);
    assert_eq!(level_percent(-0.1), 0);
}

#[test]
fn reads_the_macos_volume_settings() {
    assert_eq!(
        parse_volume_settings(
            "output volume:44, input volume:50, alert volume:100, output muted:false\n"
        ),
        Some(Volume {
            percent: 44,
            muted: false
        })
    );
    assert_eq!(
        parse_volume_settings("output volume:0, output muted:true"),
        Some(Volume {
            percent: 0,
            muted: true
        })
    );
    assert_eq!(
        parse_volume_settings(
            "output volume:missing value, input volume:50, alert volume:100, output muted:missing value"
        ),
        None
    );
    assert_eq!(parse_volume_settings(""), None);
    assert_eq!(
        parse_input_volume("output volume:44, input volume:50, output muted:false"),
        Some(50)
    );
    assert_eq!(
        parse_input_volume("output volume:44, input volume:missing value"),
        None
    );
}

#[test]
fn lists_microphones_without_the_outputs_monitors() {
    let json = r#"[
        {"index": 1, "name": "alsa_output.pci.analog-stereo.monitor",
         "description": "Monitor of Built-in Audio", "monitor_of_sink": "alsa_output.pci.analog-stereo"},
        {"index": 2, "name": "alsa_input.pci.analog-stereo",
         "description": "Built-in Audio Analog Stereo", "monitor_of_sink": "n/a"},
        {"index": 3, "name": "bluez_input.AA_BB", "description": "Headset",
         "properties": {"device.class": "sound"}},
        {"index": 4, "name": "easyeffects_sink_monitor", "description": "Effects",
         "properties": {"device.class": "monitor"}}
    ]"#;
    let mics = parse_sources_json(json, "bluez_input.AA_BB\n").unwrap();
    let ids: Vec<&str> = mics.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["alsa_input.pci.analog-stereo", "bluez_input.AA_BB"]);
    assert!(mics[1].current && !mics[0].current);
    assert_eq!(mics[0].name, "Built-in Audio Analog Stereo");
    assert!(parse_sources_json("Source #1", "x").is_none());
    let short = "1\talsa_output.pci.monitor\tPipeWire\ts16le\tIDLE\n\
2\talsa_input.pci\tPipeWire\ts16le\tRUNNING\n";
    let mics = parse_sources_short(short, "alsa_input.pci");
    assert_eq!(mics.len(), 1);
    assert!(mics[0].current);
}

#[test]
fn backfills_pipewire_native_client_pids_when_sink_input_omits_pid() {
    let sink_json = r#"[
        {
            "index": 59602,
            "client": "59601",
            "mute": false,
            "volume": {
                "front-left": { "value_percent": "100%" },
                "front-right": { "value_percent": "100%" }
            },
            "properties": {
                "application.name": "Bang-On Balls: Chronicles"
            }
        }
    ]"#;
    let clients_json = r#"[
        {
            "index": 59601,
            "properties": {
                "application.process.id": "1857852",
                "pipewire.sec.pid": "1857852"
            }
        }
    ]"#;
    let mut inputs = parse_sink_inputs_json(sink_json).expect("sink inputs parse");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].client, Some(59601));
    assert!(inputs[0].pids.is_empty());

    let clients = parse_clients_json(clients_json).expect("clients parse");
    attach_client_pids(&mut inputs, &clients);
    assert_eq!(inputs[0].pids, vec![1857852]);

    let clients_text = "Client #59601\n\tProperties:\n\t\tpipewire.sec.pid = \"1857852\"\n";
    assert_eq!(
        parse_clients_text(clients_text).get(&59601),
        Some(&vec![1857852])
    );
}

#[cfg(windows)]
#[test]
fn dropping_pipe_sink_cancels_waiting_pipe_thread() {
    use std::time::{Duration, Instant};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _enter = rt.enter();
    let parent_stop = irori_core::cmd_spec::CancellationToken::new();
    let sink = spawn_pipe_sink(GainControl::new(0.5), parent_stop.clone()).unwrap();
    let path = sink.path.clone();

    // Dropping the per-attempt sink must cancel its waiting pipe thread and
    // close the named pipe handle without cancelling the parent token.
    drop(sink);
    assert!(!parent_stop.is_cancelled());

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let open = std::fs::OpenOptions::new().write(true).open(&path);
        if let Err(err) = open
            && err.kind() == std::io::ErrorKind::NotFound
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "named pipe {path} stayed open after dropping PipeSink"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
