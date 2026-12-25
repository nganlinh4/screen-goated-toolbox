//! Cancellable non-interactive command execution (PowerShell or exact program).

mod output;
mod tree;

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::reins::{Reins, Stopped};
use super::{Trouble, answer};
use crate::overlay::computer_control::trace;
use output::Output;
use tree::Tree;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DEFAULT_TIMEOUT_SECS: u64 = 15;
const MAX_TIMEOUT_SECS: u64 = 60;
const POLL_EVERY: Duration = Duration::from_millis(20);
const MAX_STDOUT_BYTES: usize = 16 * 1024;
const MAX_STDERR_BYTES: usize = 8 * 1024;
/// Time for the last output to arrive once the command has ended. A program it
/// leaves running holds the pipes for as long as it lives.
const LAST_WORDS: Duration = Duration::from_millis(400);
const STILL_RUNNING: &str = "The command itself has ended, but a program it started is still \
    running. The output is what came until now.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum Mode {
    Shell(String),
    Program { program: String, args: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct Request {
    pub mode: Mode,
    pub cwd: Option<PathBuf>,
    pub timeout: Duration,
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let program = args
        .get("program")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mode = match (command, program) {
        (Some(_), Some(_)) => return Err("supply either command or program, not both".into()),
        (None, None) => return Err("command or program is required".into()),
        (Some(cmd), None) => Mode::Shell(cmd.to_string()),
        (None, Some(prog)) => {
            let arg_list = match args.get("args") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .ok_or_else(|| "each item in args must be a string".to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                Some(_) => return Err("args must be an array of strings".into()),
            };
            Mode::Program {
                program: prog.to_string(),
                args: arg_list,
            }
        }
    };
    let cwd = args
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(super::fs_ops::resolve_path)
        .transpose()?;
    let timeout_secs = args
        .get("timeout_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .clamp(1, MAX_TIMEOUT_SECS);
    Ok(Request {
        mode,
        cwd,
        timeout: Duration::from_secs(timeout_secs),
    })
}

/// How a command ended.
enum End {
    Exited(i32),
    TimedOut,
    Stopped(Stopped),
}

struct Ended {
    how: End,
    stdout: String,
    stderr: String,
    was_cut: bool,
    /// Something it started is still there.
    left_running: bool,
    took: Duration,
}

fn run(request: &Request, reins: &Reins) -> Result<Ended, String> {
    let started = Instant::now();
    let mut child = spawn(request)?;
    let tree = Tree::of(&child)
        .inspect_err(|error| {
            trace::event!("event=command_tree_unknown hresult={:?}", error.code());
        })
        .ok();
    let stdout = Output::of(child.stdout.take(), MAX_STDOUT_BYTES);
    let stderr = Output::of(child.stderr.take(), MAX_STDERR_BYTES);
    let how = wait_for_end(&mut child, request.timeout, started, reins);
    if !matches!(how, End::Exited(_)) {
        if let Some(tree) = &tree {
            tree.end();
        }
        let _ = child.kill();
    }
    let ended = Instant::now();
    let is_open =
        || !(stdout.is_over() && stderr.is_over()) || tree.as_ref().is_some_and(Tree::is_running);
    while is_open() && ended.elapsed() < LAST_WORDS {
        std::thread::sleep(POLL_EVERY);
    }
    let left_running = is_open();
    let ((stdout, out_was_cut), (stderr, err_was_cut)) = (stdout.so_far(), stderr.so_far());
    Ok(Ended {
        how,
        stdout,
        stderr,
        was_cut: out_was_cut || err_was_cut,
        left_running,
        took: started.elapsed(),
    })
}

fn wait_for_end(child: &mut Child, timeout: Duration, started: Instant, reins: &Reins) -> End {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return End::Exited(status.code().unwrap_or(-1)),
            Ok(None) => {}
            Err(_) => return End::Exited(-1),
        }
        if started.elapsed() >= timeout {
            return End::TimedOut;
        }
        // A voice holds the hands, but neither the command nor its time.
        if let Some(why) = reins.stop_reason() {
            return End::Stopped(why);
        }
        std::thread::sleep(POLL_EVERY);
    }
}

pub(super) fn execute(request: &Request, reins: &Reins) -> Value {
    if let Err(why) = reins.check() {
        return answer(0, 1, &[], Some(&Trouble::Stopped(why)));
    }
    let ended = match run(request, reins) {
        Ok(ended) => ended,
        Err(problem) => {
            trace::event!("event=command_failed reason=spawn");
            return json!({ "status": "problem", "problem": problem });
        }
    };
    let mut report = match ended.how {
        End::Exited(code) => json!({ "status": "done", "ok": code == 0, "exit_code": code }),
        End::TimedOut => json!({
            "status": "problem",
            "problem": format!("command timed out after {} seconds", request.timeout.as_secs()),
            "timed_out": true,
        }),
        End::Stopped(why) => answer(0, 1, &[], Some(&Trouble::Stopped(why))),
    };
    let duration_ms = ended.took.as_millis() as u64;
    trace::event!(
        "event=command_end status={} exit_code={} truncated={} left_running={} duration_ms={duration_ms}",
        trace::status(&report),
        report["exit_code"],
        ended.was_cut,
        ended.left_running
    );
    report["stdout"] = ended.stdout.into();
    report["stderr"] = ended.stderr.into();
    report["truncated"] = ended.was_cut.into();
    report["duration_ms"] = duration_ms.into();
    if ended.left_running {
        report["still_running"] = STILL_RUNNING.into();
    }
    report
}

/// The output of a short query for the system tools.
pub(super) fn run_powershell_brief(
    script: &str,
    timeout: Duration,
    reins: &Reins,
) -> Result<String, Trouble> {
    reins.check()?;
    let request = Request {
        mode: Mode::Shell(script.to_string()),
        cwd: None,
        timeout,
    };
    let failed = |problem: String| Trouble::Problem("command_failed", problem);
    let ended = run(&request, reins).map_err(failed)?;
    match ended.how {
        End::Exited(0) => Ok(ended.stdout.trim().to_string()),
        End::Exited(_) if !ended.stderr.is_empty() => Err(failed(ended.stderr)),
        End::Exited(_) => Err(failed("command failed".to_string())),
        End::TimedOut => Err(failed("Windows did not answer in time".to_string())),
        End::Stopped(why) => Err(why.into()),
    }
}

fn spawn(request: &Request) -> Result<Child, String> {
    let mut cmd = match &request.mode {
        Mode::Shell(script) => {
            // On one line with the script, so that errors name its own lines.
            let full = format!(
                "$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
                 $ProgressPreference = 'SilentlyContinue'; \
                 if ($PSStyle) {{ $PSStyle.OutputRendering = 'PlainText' }}; {script}"
            );
            let utf16: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let encoded = STANDARD.encode(utf16);
            let mut ps = Command::new(shell_binary());
            ps.args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-OutputFormat",
                "Text",
                "-EncodedCommand",
                &encoded,
            ]);
            ps
        }
        Mode::Program { program, args } => {
            let mut proc = Command::new(program);
            proc.args(args);
            proc
        }
    };
    let folder = request.cwd.clone().or_else(dirs::home_dir);
    if let Some(folder) = folder {
        if !folder.is_dir() {
            return Err(format!(
                "nothing was run: the folder {} does not exist",
                folder.display()
            ));
        }
        cmd.current_dir(folder);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("could not start command: {error}"))
}

fn shell_binary() -> &'static str {
    static SHELL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    SHELL.get_or_init(|| {
        let on_path = std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join("pwsh.exe").is_file())
        });
        if on_path {
            "pwsh.exe"
        } else {
            "powershell.exe"
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn run_now(args: Value) -> Value {
        execute(&parse(&args).unwrap(), &Reins::default())
    }

    #[test]
    fn parse_validates_shell_and_program_modes() {
        assert!(parse(&json!({})).is_err());
        assert!(parse(&json!({"command": "echo 1", "program": "cmd"})).is_err());
        let shell = parse(&json!({"command": "Write-Output 42", "timeout_seconds": 999})).unwrap();
        assert_eq!(shell.timeout, Duration::from_secs(MAX_TIMEOUT_SECS));
        let prog = parse(&json!({"program": "cmd.exe", "args": ["/c", "echo", "hi"]})).unwrap();
        assert!(matches!(prog.mode, Mode::Program { .. }));
    }

    #[test]
    fn executes_powershell_utf8_and_captures_output() {
        let res = run_now(json!({"command": "Write-Output 'ok-123 크기'"}));
        assert_eq!(res["status"], "done");
        assert_eq!(res["ok"], true);
        assert_eq!(res["exit_code"], 0);
        assert_eq!(res["stdout"], "ok-123 크기");
        assert!(res.get("still_running").is_none(), "{res}");
    }

    #[test]
    fn a_shell_error_reads_as_text() {
        let res = run_now(json!({"command": "throw 'it broke'"}));
        assert_eq!(res["ok"], false);
        let told = res["stderr"].as_str().unwrap();
        assert!(told.contains("it broke"), "{told}");
        assert!(
            !told.contains("CLIXML") && !told.contains('\u{1b}'),
            "{told}"
        );
    }

    #[test]
    fn a_program_left_running_does_not_keep_the_hands() {
        let started = Instant::now();
        let left = "echo begun& start /b ping -n 6 127.0.0.1";
        let res = run_now(json!({"program": "cmd.exe", "args": ["/c", left]}));
        assert!(started.elapsed() < Duration::from_secs(3), "{res}");
        assert_eq!(res["status"], "done");
        assert!(res["stdout"].as_str().unwrap().starts_with("begun"));
        assert!(res["still_running"].is_string(), "{res}");
    }

    #[test]
    fn a_timeout_ends_everything_and_keeps_the_output() {
        let started = Instant::now();
        let script = "[Console]::Out.WriteLine('begun'); cmd /c 'ping -n 30 127.0.0.1 >nul'";
        let res = run_now(json!({"command": script, "timeout_seconds": 5}));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(res["timed_out"], true);
        assert_eq!(res["stdout"], "begun");
        assert!(res.get("still_running").is_none(), "{res}");
    }

    #[test]
    fn a_missing_folder_runs_nothing() {
        let nowhere = std::env::temp_dir().join(format!("sgt-no-folder-{}", std::process::id()));
        let res = run_now(json!({"command": "Write-Output 'ran'", "cwd": nowhere}));
        assert_eq!(res["status"], "problem");
        assert!(res.get("stdout").is_none());
    }

    #[test]
    fn cancellation_kills_running_command_promptly() {
        let reins = Arc::new(Reins::default());
        let stopper = Arc::clone(&reins);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            stopper.stop(Stopped::PressedStop);
        });
        let started = Instant::now();
        let req = parse(&json!({"command": "Start-Sleep -Seconds 30"})).unwrap();
        let res = execute(&req, &reins);
        assert_eq!(res["status"], "stopped");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
