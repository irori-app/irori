use super::*;

fn node(pid: u32, ppid: u32, pgid: Option<u32>, start_ticks: Option<u64>) -> ProcessNode {
    ProcessNode {
        pid,
        ppid,
        pgid,
        start_ticks,
    }
}

#[test]
fn collect_descendants_walks_multi_hop_and_setsid_children() {
    // 10 (Irori, pgid 10) -> 100 (launcher, pgid 100)
    //   -> 101 (helper in same pgid 100)
    //     -> 102 (game called setsid -> pgid 102)
    //       -> 103 (child in pgid 102)
    //   -> 104 (group member with ppid=1 after intermediate exited, pgid 100)
    // 200 (unrelated process, ppid 1, pgid 200)
    let table = [
        node(1, 0, Some(1), Some(1)),
        node(10, 1, Some(10), Some(50)),
        node(100, 10, Some(100), Some(100)),
        node(101, 100, Some(100), Some(101)),
        node(102, 101, Some(102), Some(102)),
        node(103, 102, Some(102), Some(103)),
        node(104, 1, Some(100), Some(104)),
        node(200, 1, Some(200), Some(200)),
    ];

    let targets = collect_descendants(&table, &[100], true, 10);
    assert_eq!(
        targets.pids,
        vec![
            (100, Some(100)),
            (101, Some(101)),
            (102, Some(102)),
            (103, Some(103)),
            (104, Some(104)),
        ]
    );
    assert_eq!(targets.child_pgids, vec![102]);
}

#[test]
fn collect_descendants_respects_include_seed_pgrps_false() {
    // Steam (pgid 50) spawned game (pid 51, pgid 50) which spawned child (pid 52, pgid 50)
    // and detached launcher (pid 53, pgid 53). With include_seed_pgrps = false,
    // Steam (50) and sibling game (54, pgid 50) must NOT be touched.
    let table = [
        node(1, 0, Some(1), Some(1)),
        node(10, 1, Some(10), Some(10)),
        node(50, 1, Some(50), Some(50)),
        node(51, 50, Some(50), Some(51)),
        node(52, 51, Some(50), Some(52)),
        node(53, 51, Some(53), Some(53)),
        node(54, 50, Some(50), Some(54)),
    ];

    let targets = collect_descendants(&table, &[51], false, 10);
    assert_eq!(
        targets.pids,
        vec![(51, Some(51)), (52, Some(52)), (53, Some(53))]
    );
    assert_eq!(targets.child_pgids, vec![53]);
}

#[test]
fn collect_descendants_never_targets_self_ancestors_pid0_pid1_or_self_pgid() {
    // Ancestor chain: 1 -> 5 (shell, pgid 5) -> 10 (Irori, pgid 10)
    // Even if passed directly as seeds or sharing pgid, none may be targeted.
    let table = [
        node(1, 0, Some(1), Some(1)),
        node(5, 1, Some(5), Some(5)),
        node(10, 5, Some(10), Some(10)),
        node(11, 10, Some(10), Some(11)),
        node(20, 10, Some(20), Some(20)),
    ];

    let targets = collect_descendants(&table, &[0, 1, 5, 10], true, 10);
    assert!(targets.pids.is_empty());
    assert!(targets.child_pgids.is_empty());

    // Cyclic ppid must terminate cleanly.
    let cyclic = [
        node(10, 20, Some(10), Some(1)),
        node(20, 10, Some(20), Some(2)),
        node(30, 31, Some(30), Some(3)),
        node(31, 30, Some(30), Some(4)),
    ];
    let cyc = collect_descendants(&cyclic, &[30], true, 10);
    assert_eq!(cyc.pids, vec![(30, Some(3)), (31, Some(4))]);
}

#[test]
fn filter_snapshot_for_force_rejects_reused_pids_and_keeps_reparented_survivors() {
    let previous = ProcessTreeSnapshot {
        pids: vec![(100, Some(1000)), (101, Some(1001)), (102, Some(1002))],
        #[cfg(unix)]
        child_pgids: vec![101],
    };
    // 100 exited; 101 was reparented to PID 1 with same start_ticks (must survive filter);
    // 102 was reused by a different process with start_ticks 9999 (must be rejected).
    let live = [
        node(1, 0, Some(1), Some(1)),
        node(10, 1, Some(10), Some(50)),
        node(101, 1, Some(101), Some(1001)),
        node(102, 1, Some(102), Some(9999)),
    ];
    let surviving = filter_snapshot_for_force(&live, &previous, 10);
    assert_eq!(surviving, vec![101]);
}

#[test]
fn parse_linux_proc_stat_handles_spaces_parens_and_non_utf8_comm() {
    // 22 fields total: pid (comm) state ppid pgrp session tty_nr tpgid flags
    // minflt cminflt majflt cmajflt utime stime cutime cstime priority nice
    // num_threads itrealvalue starttime
    let raw = b"4242 (Game (DX12) Main) S 1000 4200 1000 0 -1 4194304 1 2 3 4 5 6 7 8 20 0 4 0 987654 123\n";
    assert_eq!(
        parse_linux_proc_stat(4242, raw),
        Some(node(4242, 1000, Some(4200), Some(987_654)))
    );

    let mut non_utf8 = b"77 (".to_vec();
    non_utf8.extend_from_slice(&[0xff, 0xfe]);
    non_utf8.extend_from_slice(b") R 12 77 12 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0 55555\n");
    assert_eq!(
        parse_linux_proc_stat(77, &non_utf8),
        Some(node(77, 12, Some(77), Some(55_555)))
    );

    assert_eq!(parse_linux_proc_stat(1, b"1 (broken"), None);
    assert_eq!(parse_linux_proc_stat(1, b"1 (ok) S bad 1"), None);
}

#[test]
fn parse_unix_ps_tree_parses_standard_and_skips_malformed() {
    let stdout = "  100    1  100\n  101  100  100\n  102  101  102\nbad line here\n\n";
    assert_eq!(
        parse_unix_ps_tree(stdout),
        vec![
            node(100, 1, Some(100), None),
            node(101, 100, Some(100), None),
            node(102, 101, Some(102), None),
        ]
    );
}

#[cfg(windows)]
#[tokio::test]
async fn windows_process_job_tracks_grandchild_and_terminates_full_tree() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("grandchild.pid");
    let pid_file_str = pid_file.to_string_lossy().replace('\'', "''");
    // Spawn a PowerShell launcher that spawns a background PowerShell sleep
    // (grandchild), writes the grandchild's PID, and exits immediately!
    let script = format!(
        "$p = Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru; \
         Set-Content -Path '{pid_file_str}' -Value $p.Id -NoNewline"
    );
    let mut child = crate::process::spawn(
        &crate::process::CommandSpec::new("powershell.exe")
            .args(["-NoProfile", "-Command", &script])
            .console(crate::process::ConsoleWindow::Hidden),
        None,
    )
    .unwrap();
    let job = ProcessJob::attach_child(&child).expect("Win32 Job Object attaches to child");

    // Wait for the launcher itself to exit while leaving its grandchild running.
    let status = tokio::time::timeout(Duration::from_secs(15), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());

    let grandchild_pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let job_pids = job.pids();
    assert!(
        job_pids.contains(&grandchild_pid),
        "job must still track surviving grandchild {grandchild_pid} after launcher exited; got {job_pids:?}"
    );

    job.terminate_force();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while job.has_live_processes() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        !job.has_live_processes(),
        "TerminateJobObject must end all processes in the job; remaining {:?}",
        job.pids()
    );
}

#[cfg(windows)]
#[tokio::test]
async fn windows_process_job_drop_does_not_kill_running_game() {
    use std::time::Duration;

    let mut child = crate::process::spawn(
        &crate::process::CommandSpec::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .console(crate::process::ConsoleWindow::Hidden),
        None,
    )
    .unwrap();
    let job = ProcessJob::attach_child(&child).expect("Win32 Job Object attaches");
    assert!(job.has_live_processes());
    // Dropping the Job handle without terminate_force must leave the game alive
    // (required for session survival across Irori restarts).
    drop(job);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        child.try_wait().unwrap().is_none(),
        "dropping ProcessJob must not kill the process"
    );
    crate::process::terminate(&mut child).await;
}

#[cfg(windows)]
#[tokio::test]
async fn windows_kill_tree_force_terminates_parent_and_child() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let pid_file_str = pid_file.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$p = Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru; \
         Set-Content -Path '{pid_file_str}' -Value $p.Id -NoNewline; \
         Start-Sleep -Seconds 60"
    );
    let mut child = crate::process::spawn(
        &crate::process::CommandSpec::new("powershell.exe")
            .args(["-NoProfile", "-Command", &script])
            .console(crate::process::ConsoleWindow::Hidden),
        None,
    )
    .unwrap();
    let parent_pid = child.id().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let child_pid: u32 = loop {
        if let Ok(raw) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = raw.trim().parse::<u32>()
        {
            break pid;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "child did not write pid file"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    kill_tree_force(&[parent_pid], false, None);
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .unwrap();
    let end_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while tree_win::process_creation_time(child_pid).is_some()
        && std::time::Instant::now() < end_deadline
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        tree_win::process_creation_time(child_pid).is_none(),
        "descendant {child_pid} survived kill_tree_force"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn unix_terminate_kills_setsid_descendant_outside_process_group() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("detached.pid");
    // Spawn a launcher that creates a new session (setsid) child via Python or sh,
    // writes its PID, and stays running.
    let script = format!(
        "python3 -c 'import os, time; os.setsid(); open(\"{}\", \"w\").write(str(os.getpid())); time.sleep(60)' & wait",
        pid_file.display()
    );
    let mut child = crate::process::spawn(
        &crate::process::CommandSpec::new("sh").args(["-c", &script]),
        None,
    )
    .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let detached_pid: u32 = loop {
        if let Ok(raw) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = raw.trim().parse::<u32>()
        {
            break pid;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "detached child did not start"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    };

    crate::process::terminate(&mut child).await;
    let end_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while nix::sys::signal::kill(nix::unistd::Pid::from_raw(detached_pid as i32), None).is_ok()
        && std::time::Instant::now() < end_deadline
    {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(detached_pid as i32), None).is_err(),
        "setsid descendant {detached_pid} survived terminate()"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn unix_kill_pids_tree_kills_non_leader_child_and_its_descendant() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let pids_file = dir.path().join("pids.txt");
    let script = format!(
        "( sleep 60 & echo $! > \"{}\".grandchild; wait ) & echo $! > \"{}\".child; wait",
        pids_file.display(),
        pids_file.display()
    );
    let mut parent = crate::process::spawn(
        &crate::process::CommandSpec::new("sh").args(["-c", &script]),
        None,
    )
    .unwrap();
    let child_file = format!("{}.child", pids_file.display());
    let gc_file = format!("{}.grandchild", pids_file.display());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let (child_pid, gc_pid): (u32, u32) = loop {
        if let (Ok(c), Ok(g)) = (
            std::fs::read_to_string(&child_file),
            std::fs::read_to_string(&gc_file),
        ) && let (Ok(c), Ok(g)) = (c.trim().parse::<u32>(), g.trim().parse::<u32>())
        {
            break (c, g);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "child/grandchild did not write pid files"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    };

    // `child_pid` is NOT the process group leader (parent is). `kill_pids_tree`
    // must kill child_pid AND gc_pid without hitting ESRCH.
    kill_pids_tree(&[child_pid], true);
    let end_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while (nix::sys::signal::kill(nix::unistd::Pid::from_raw(child_pid as i32), None).is_ok()
        || nix::sys::signal::kill(nix::unistd::Pid::from_raw(gc_pid as i32), None).is_ok())
        && std::time::Instant::now() < end_deadline
    {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(child_pid as i32), None).is_err(),
        "non-leader child {child_pid} survived kill_pids_tree"
    );
    assert!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(gc_pid as i32), None).is_err(),
        "grandchild {gc_pid} survived kill_pids_tree"
    );
    crate::process::terminate(&mut parent).await;
}
