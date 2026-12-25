#![allow(clippy::unwrap_used)]

use super::*;

const NOW: i64 = 10_000_000_000;

fn record(pid: u32, status: &str, minutes: i64) -> claude::Record {
    claude::Record {
        pid,
        session_id: format!("s{pid}"),
        name: format!("phiên {pid}"),
        folder: "/work".to_owned(),
        status: status.to_owned(),
        since: NOW - minutes * 60_000,
        written: NOW - minutes * 60_000,
    }
}

#[test]
fn only_an_idle_session_without_a_command_can_be_ticked() {
    let table = parse_ps(
        "  10 1 1000 1-00:00:00 claude
         11 1 1000 1-00:00:00 node /usr/lib/claude-code/cli.js
         12 1 1000 1-00:00:00 claude --resume x
         13 1 1000 1-00:00:00 claude
         130 13 500 1-00:00:00 /bin/bash -c source /h/.claude/shell-snapshots/s.sh && eval 'npm run dev'
         14 1 1000 1-00:00:00 vim notes
         15 1 1000 1-00:00:00 claude
         101 10 2000 1-00:00:00 node mcp-server.js",
    );
    let records = [
        record(10, "idle", 90),
        record(11, "busy", 60),
        record(12, "waiting", 45),
        record(13, "idle", 40),
        record(14, "idle", 80),
        record(15, "idle", 5),
    ];
    let shown: Vec<_> = quiet(&records, &table, NOW)
        .into_iter()
        .map(|(pid, one)| (pid, one.quiet_minutes, one.bytes, one.reason))
        .collect();
    let why = |text: &str| Some(text.to_owned());
    let kib = |n: u64| Some(n * 1024);
    assert_eq!(
        shown,
        [
            (10, 90, kib(3000), None),
            (11, 60, kib(1000), why(WORKING)),
            (12, 45, kib(1000), why(ASKING)),
            (13, 40, kib(1500), why(COMMAND)),
        ],
        "the number of 14 went to another program, 15 is not quiet for long"
    );
}

#[test]
fn a_record_older_than_the_process_of_its_number_is_not_that_session() {
    // The computer went off; after it started again the number is another Claude's.
    let table = parse_ps("10 1 1000 01:00 claude\n11 1 1000 2-03:04:05 claude");
    let records = [record(10, "idle", 90), record(11, "idle", 90)];
    let shown: Vec<_> = quiet(&records, &table, NOW)
        .into_iter()
        .map(|(pid, _)| pid)
        .collect();
    assert_eq!(shown, [11]);
}

#[test]
fn the_table_of_windows_reads_the_same() {
    let json = r#"[{"ProcessId":4,"ParentProcessId":1,"WorkingSetSize":2048,
        "CommandLine":"C:\\x\\claude.exe"},{"ProcessId":5,"ParentProcessId":4,
        "WorkingSetSize":1,"CommandLine":null}]"#;
    let table = parse_cim(json);
    assert_eq!(table.len(), 2);
    assert!(table[0].claude && !table[1].claude);
    assert_eq!(under(&table, 4), (2049, false));
}

#[cfg(unix)]
#[tokio::test]
async fn a_ticked_session_is_asked_to_end_and_one_that_works_again_is_not() {
    use std::os::unix::process::CommandExt as _;
    let home = std::env::temp_dir().join(format!("pa-quiet-{}", std::process::id()));
    let claude_home = home.join(".claude");
    std::fs::create_dir_all(claude_home.join("sessions")).unwrap();
    let spawn = || {
        let mut command = std::process::Command::new("sleep");
        command.arg0("claude").arg("60").spawn().unwrap()
    };
    let (mut idle, mut busy) = (spawn(), spawn());
    for (child, id, status) in [(&idle, "a", "idle"), (&busy, "b", "busy")] {
        let record = serde_json::json!({ "pid": child.id(), "sessionId": id, "kind": "interactive",
            "name": id, "cwd": "/work", "status": status, "statusUpdatedAt": 0 });
        let file = claude_home.join(format!("sessions/{}.json", child.id()));
        std::fs::write(file, record.to_string()).unwrap();
    }
    let mut config = crate::orchestra::Config::new(home.clone(), home.clone());
    config.claude_home = claude_home;
    let service = pa_orchestra::service::Service::start(pa_orchestra::service::Config {
        file: home.join("orchestra.json"),
        claude: "no-such-program".into(),
        extra_args: Vec::new(),
        idle: std::time::Duration::from_mins(1),
        omp: None,
        sessions: None,
    })
    .await
    .unwrap();
    let context = Context { config, service };
    let ids = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
    let done = sleep(&context, &ids, NOW).await.unwrap();
    assert_eq!(done.slept, ["a"]);
    let kept: Vec<_> = done.kept.iter().map(|one| one.reason.as_str()).collect();
    assert_eq!(kept, [WORKING, GONE]);
    assert!(!idle.wait().unwrap().success(), "ended by the signal");
    assert!(busy.try_wait().unwrap().is_none(), "still running");
    busy.kill().unwrap();
    busy.wait().unwrap();
    context.service.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}
