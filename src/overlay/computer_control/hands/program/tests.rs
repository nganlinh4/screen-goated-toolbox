//! Real programs in a real shell. None of them touches a window, an input
//! device or anything outside of a folder of its own.

use std::sync::Arc;

use super::*;
use crate::overlay::computer_control::hands::reins::Stopped;

fn request(code: &str, seconds: u64) -> Request {
    parse(&json!({ "purpose": "a test", "code": code, "timeout_seconds": seconds })).unwrap()
}

fn run(bench: &mut Bench, code: &str) -> Value {
    bench.run(&request(code, 30), None, &Reins::default()).body
}

fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("sgt-program-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn a_program_needs_code_and_ends_in_time() {
    assert!(parse(&json!({ "purpose": "nothing" })).is_err());
    assert!(parse(&json!({ "code": "x".repeat(MOST_CODE_CHARS + 1) })).is_err());
    let longest = Duration::from_secs(LONGEST_SECONDS);
    assert_eq!(request("1", 99_999).timeout, longest);
    assert_eq!(
        parse(&json!({ "code": "1" })).unwrap().timeout.as_secs(),
        60
    );
}

#[test]
fn what_one_program_leaves_the_next_one_finds() {
    let mut bench = Bench::default();
    let first = run(
        &mut bench,
        "$kept = 'über 한국어'; function Twice($n) { 2 * $n }",
    );
    assert_eq!(
        (&first["status"], &first["output"]),
        (&json!("done"), &json!("nothing"))
    );
    let second = run(&mut bench, "\"$kept $(Twice 21)\"");
    assert_eq!(second["output"], "über 한국어 42");
    assert_eq!(second["program"], "\"$kept $(Twice 21)\"");
}

#[test]
fn everything_that_is_printed_arrives_in_order_and_readable() {
    let code = "'first'; [pscustomobject]@{ Name = 'a'; Size = 5 }; \
                [pscustomobject]@{ Name = 'b'; Size = 70 }; Write-Host 'told'; \
                Write-Warning 'careful'; Get-Item C:\\Windows | Select-Object Name; 3";
    let output = run(&mut Bench::default(), code)["output"].clone();
    let lines: Vec<&str> = output.as_str().unwrap().lines().collect();
    assert_eq!(lines[0], "first");
    assert!(
        lines[1].starts_with("Name") && lines[1].ends_with("Size"),
        "{lines:?}"
    );
    assert!(
        lines[3].starts_with('a') && lines[4].ends_with("70"),
        "{lines:?}"
    );
    assert_eq!(lines[5..7], ["told", "WARNING: careful"]);
    assert_eq!(lines.last(), Some(&"3"));
}

#[test]
fn an_error_says_where_it_happened_and_does_not_hide_the_rest() {
    let mut bench = Bench::default();
    let code = "'before'\nGet-Item 'C:\\no such thing here'\n'after'";
    let went_on = run(&mut bench, code);
    assert_eq!(
        (&went_on["status"], &went_on["errors_on_the_way"]),
        (&json!("done"), &json!(1))
    );
    let output = went_on["output"].as_str().unwrap();
    assert!(
        output.contains("ERROR: ") && output.contains("line 2"),
        "{output}"
    );
    assert!(output.starts_with("before") && output.ends_with("after"));
    let broke_off = run(&mut bench, "'before'; throw 'enough'; 'after'");
    assert_eq!(broke_off["status"], "problem");
    assert!(broke_off["problem"].as_str().unwrap().contains("enough"));
    assert_eq!(broke_off["output"], "before");
    let nonsense = run(&mut bench, "if (");
    assert_eq!(nonsense["status"], "problem", "{nonsense}");
    assert_eq!(run(&mut bench, "'still here'")["output"], "still here");
}

#[test]
fn a_program_can_call_the_app_and_catch_what_it_says() {
    let mut bench = Bench::default();
    let screen = run(
        &mut bench,
        "$s = Get-Screen; $s.Width -gt 0; $s.WorkHeight -le $s.Height",
    );
    assert_eq!(screen["output"], "True\nTrue", "{screen}");
    let caught = run(
        &mut bench,
        "try { Send-Pointer -X -99999 -Y 0 } catch { \"caught: $_\" }; 'on'",
    );
    let output = caught["output"].as_str().unwrap();
    assert!(
        output.contains("caught: ") && output.contains("no screen"),
        "{output}"
    );
    assert!(output.ends_with("on"));
    let none = run(
        &mut bench,
        "Get-Window -Title 'no title is like this 7391' | Get-Control",
    );
    assert_eq!(none["status"], "problem", "{none}");
}

#[test]
fn a_shell_that_was_closed_is_opened_again() {
    let mut bench = Bench::default();
    let closed = run(&mut bench, "$gone = 1; 'bye'; [Environment]::Exit(3)");
    assert_eq!(
        (&closed["status"], &closed["output"]),
        (&json!("problem"), &json!("bye"))
    );
    assert_eq!(closed["exit_code"], 3);
    assert_eq!(run(&mut bench, "\"new: $gone\"; exit")["output"], "new:");
    let ended = run(&mut bench, "'last'; exit");
    assert_eq!(
        (&ended["status"], &ended["output"]),
        (&json!("done"), &json!("last"))
    );
}

/// Whether something is added to `file` within `time`.
fn grows_within(file: &std::path::Path, time: Duration) -> bool {
    let size = || {
        std::fs::metadata(file)
            .map(|about| about.len())
            .unwrap_or(0)
    };
    let (before, until) = (size(), Instant::now() + time);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
        if size() != before {
            return true;
        }
    }
    false
}

#[test]
fn a_stop_ends_at_once_what_the_program_started_and_nothing_older() {
    let folder = folder("stop");
    let script = |name: &str, lines: &str| {
        let file = folder.join(name);
        std::fs::write(&file, format!("@echo off\r\n{lines}\r\n")).unwrap();
        file.display().to_string()
    };
    let wait = "ping -n 2 127.0.0.1 >nul";
    let write = format!("for /l %%i in (1,1,60) do (echo x>>\"%~1.txt\" & {wait})");
    let write = script("write.cmd", &write);
    // What it starts begins only while the next program is running.
    let late = format!("{wait}\r\n{wait}\r\ncmd /c \"\"{write}\" older\"");
    let late = script("late.cmd", &late);
    let start = |what: &str| {
        format!(
            "Start-Process cmd.exe -WindowStyle Hidden -WorkingDirectory '{}' -ArgumentList '/c {what}'",
            folder.display()
        )
    };
    let (older, newer) = (folder.join("older.txt"), folder.join("newer.txt"));
    let mut bench = Bench::default();
    let opened = run(&mut bench, &start(&format!("\"\"{late}\"\"")));
    assert_eq!(opened["status"], "done");
    let reins = Arc::new(Reins::default());
    let (stopper, both) = (Arc::clone(&reins), [older.clone(), newer.clone()]);
    let stop = std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(25);
        while Instant::now() < until && !both.iter().all(|file| file.exists()) {
            std::thread::sleep(Duration::from_millis(50));
        }
        stopper.stop(Stopped::PressedStop);
        Instant::now()
    });
    let start_it = start(&format!("\"\"{write}\" newer\""));
    let code = format!("'begun'; {start_it}; Start-Sleep -Seconds 40");
    let stopped = bench.run(&request(&code, 60), None, &reins).body;
    assert!(stop.join().unwrap().elapsed() < Duration::from_secs(3));
    assert_eq!(
        (&stopped["status"], &stopped["output"]),
        (&json!("stopped"), &json!("begun"))
    );
    assert!(newer.exists() && !grows_within(&newer, Duration::from_secs(3)));
    assert!(older.exists() && grows_within(&older, Duration::from_secs(15)));
    // Ends the older one, too.
    let end = "Get-CimInstance Win32_Process -Filter \"Name='cmd.exe'\" | \
               Where-Object { $_.CommandLine -like '*sgt-program-stop*' } | \
               ForEach-Object { Stop-Process -Id $_.ProcessId -Force }";
    assert_eq!(run(&mut bench, end)["status"], "done");
    std::thread::sleep(Duration::from_millis(1200));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_program_that_takes_too_long_is_ended_and_keeps_its_output() {
    let mut bench = Bench::default();
    // Opening PowerShell takes seconds on a busy computer and is not limited here.
    assert_eq!(run(&mut bench, "'open'")["output"], "open");
    let started = Instant::now();
    let late = bench.run(
        &request("'begun'; while ($true) {}", 3),
        None,
        &Reins::default(),
    );
    assert!(started.elapsed() < Duration::from_secs(8));
    assert_eq!(
        (&late.body["status"], &late.body["output"]),
        (&json!("problem"), &json!("begun"))
    );
    assert!(
        late.body["problem"]
            .as_str()
            .unwrap()
            .contains("after 3 seconds")
    );
}

#[test]
fn what_is_deleted_goes_to_the_recycle_bin_unless_it_is_temporary() {
    // Only looks at how the function decides; nothing of the user is deleted.
    let folder = folder("delete");
    let file = folder.join("a [1].txt");
    std::fs::write(&file, "x").unwrap();
    let mut bench = Bench::default();
    let tried = run(
        &mut bench,
        &format!(
            "Remove-Item -LiteralPath '{}' -WhatIf; 'still'",
            file.display()
        ),
    );
    assert_eq!(tried["status"], "done", "{tried}");
    assert!(file.exists());
    let gone = run(
        &mut bench,
        &format!("Remove-Item -LiteralPath '{}'", file.display()),
    );
    assert_eq!(
        (&gone["status"], &gone["output"]),
        (&json!("done"), &json!("nothing"))
    );
    assert!(!file.exists());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_query_gives_its_words_and_no_errors() {
    let mut bench = Bench::default();
    let within = Duration::from_secs(20);
    let asked = bench.ask(
        "ConvertTo-Json @{ a = 1 } -Compress",
        within,
        &Reins::default(),
    );
    assert!(matches!(asked, Ok(words) if words == "{\"a\":1}"));
    let failed = bench.ask("Get-Item 'C:\\no such thing'", within, &Reins::default());
    assert!(failed.is_err());
}
