//! One PowerShell that stays open, so that a program starts at once and finds
//! what the ones before it left. While a program runs, it may call the app.
//!
//! ```text
//!  app ── {"run": code} ─────────────────────────► shell
//!      ◄─ {"out": line} ──────────────────────────
//!      ◄─ {"call": name, "with": {..}} ───────────   the native functions
//!      ── {"value": ..} or {"problem": ..} ──────►
//!      ◄─ {"over": true, "faults": n, "problem"} ─
//! ```

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::pipe::{Direction, Pipe};
use super::tree::Tree;
use crate::overlay::computer_control::hands::reins::{Reins, Stopped};
use crate::system_command::{background_command, system_relative_executable};

const KIT: &str = include_str!("kit.ps1");
/// Part of every Windows, always the same, and with all that Windows offers.
const SHELL: [&str; 3] = ["WindowsPowerShell", "v1.0", "powershell.exe"];
const STARTS_WITHIN: Duration = Duration::from_secs(15);
const LOOK_AROUND: Duration = Duration::from_millis(15);
/// How long a shell that hung up takes to be gone.
const GONE_WITHIN: Duration = Duration::from_secs(5);
/// How much of the beginning and of the end of a long output is kept.
const FIRST_CHARS: usize = 9_000;
const LAST_CHARS: usize = 4_000;

/// What a native function is asked: its name, and what for. It replies with a
/// `value`, and with a `warning` if there is one.
pub(super) type Native<'a> = dyn FnMut(&str, &Value) -> Result<Value, String> + 'a;

pub(super) enum End {
    Over,
    /// It broke off with this.
    Failed(String),
    /// The program closed the shell, with this exit code if there is one.
    Closed(Option<i32>),
    TimedOut,
    Stopped(Stopped),
}

pub(super) struct Ended {
    pub how: End,
    pub output: String,
    /// Errors that it went on after.
    pub faults: u64,
}

pub(super) struct Session {
    child: Child,
    tree: Option<Tree>,
    orders: File,
    said: Receiver<String>,
    /// Something was cut off in the middle, so it cannot go on.
    pub(super) is_broken: bool,
}

impl Session {
    pub(super) fn start() -> Result<Self> {
        let started = Instant::now();
        let to_shell = Pipe::create(Direction::ToShell)?;
        let from_shell = Pipe::create(Direction::FromShell)?;
        let shell = system_relative_executable(&SHELL).context("find PowerShell")?;
        let mut child = background_command(shell)
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Sta"])
            .args(["-ExecutionPolicy", "Bypass", "-EncodedCommand"])
            .arg(encoded(&opening(&to_shell.name, &from_shell.name)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("start PowerShell")?;
        let tree = Tree::of(&child)
            .inspect_err(|error| {
                sgt_control_core::trace_event!(
                    "event=program_tree_unknown hresult={:?}",
                    error.code()
                );
            })
            .ok();
        let until = started + STARTS_WITHIN;
        let id = child.id();
        let mut connect =
            |pipe: Pipe| pipe.connected_to(id, until, || matches!(child.try_wait(), Ok(None)));
        let connected = connect(to_shell).and_then(|orders| Ok((orders, connect(from_shell)?)));
        let (orders, answers) = connected.inspect_err(|_| {
            let _ = child.kill();
        })?;
        let mut session = Self {
            child,
            tree,
            orders,
            said: lines_of(answers),
            is_broken: false,
        };
        session.tell(&json!({ "kit": KIT }))?;
        let left = until.saturating_duration_since(Instant::now());
        let first = session.said.recv_timeout(left).unwrap_or_default();
        ensure!(
            first.contains("ready"),
            "PowerShell did not take the native functions: {first}"
        );
        sgt_control_core::trace_event!(
            "event=program_shell_ready duration_ms={}",
            started.elapsed().as_millis()
        );
        Ok(session)
    }

    fn tell(&mut self, message: &Value) -> std::io::Result<()> {
        let mut line = message.to_string();
        line.push('\n');
        self.orders.write_all(line.as_bytes())
    }

    fn closed(&mut self) -> End {
        let until = Instant::now() + GONE_WITHIN;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return End::Closed(status.code()),
                Ok(None) if Instant::now() < until => std::thread::sleep(LOOK_AROUND),
                _ => return End::Closed(None),
            }
        }
    }

    /// Run `code` to its end, or until the user wants something else.
    pub(super) fn run(
        &mut self,
        code: &str,
        longest: Duration,
        reins: &Reins,
        native: &mut Native,
    ) -> Ended {
        let before = self.tree.as_ref().map(Tree::before);
        let started = Instant::now();
        let mut output = Output::default();
        let mut faults = 0;
        let how = if self.tell(&json!({ "run": code })).is_err() {
            self.closed()
        } else {
            loop {
                // A voice holds the hands, but neither the program nor its time.
                if let Some(why) = reins.stop_reason() {
                    break End::Stopped(why);
                }
                if started.elapsed() >= longest {
                    break End::TimedOut;
                }
                let line = match self.said.recv_timeout(LOOK_AROUND) {
                    Ok(line) => line,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break self.closed(),
                };
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(call) = message["call"].as_str() {
                    let reply = match native(call, &message["with"]) {
                        Ok(reply) => reply,
                        Err(problem) => json!({ "problem": problem }),
                    };
                    if self.tell(&reply).is_err() {
                        break self.closed();
                    }
                } else if let Some(words) = message["out"].as_str() {
                    output.add(words);
                } else if message["over"] == true {
                    faults = message["faults"].as_u64().unwrap_or(0);
                    break match message["problem"].as_str() {
                        Some(problem) => End::Failed(problem.to_string()),
                        None => End::Over,
                    };
                }
            }
        };
        if !matches!(how, End::Over | End::Failed(_)) {
            self.is_broken = true;
            let _ = self.child.kill();
            if let (Some(tree), Some(before)) = (&self.tree, &before) {
                tree.end_what_followed(before);
            }
        }
        Ended {
            how,
            output: output.told(),
            faults,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // What its programs opened for the user stays.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Connects the two pipes, takes the native functions, and leaves the rest to
/// them. A command line is too short for all of that.
fn opening(to_shell: &str, from_shell: &str) -> String {
    format!(
        "$SgtUtf8 = New-Object Text.UTF8Encoding($false); \
         $SgtFrom = New-Object IO.Pipes.NamedPipeClientStream('.', '{to_shell}', 'In'); \
         $SgtFrom.Connect(10000); \
         $SgtTo = New-Object IO.Pipes.NamedPipeClientStream('.', '{from_shell}', 'Out'); \
         $SgtTo.Connect(10000); \
         $SgtIn = New-Object IO.StreamReader($SgtFrom, $SgtUtf8); \
         $SgtOut = New-Object IO.StreamWriter($SgtTo, $SgtUtf8); $SgtOut.AutoFlush = $true; \
         . ([scriptblock]::Create((ConvertFrom-Json $SgtIn.ReadLine()).kit))"
    )
}

fn encoded(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    STANDARD.encode(bytes)
}

fn lines_of(answers: File) -> Receiver<String> {
    let (sender, said) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(answers).lines() {
            let Ok(line) = line else { return };
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    said
}

/// The beginning and the end of what a program printed. The middle of a long
/// output is what a reader misses least.
#[derive(Default)]
struct Output {
    first: String,
    last: std::collections::VecDeque<char>,
    first_chars: usize,
    left_out: usize,
}

impl Output {
    fn add(&mut self, words: &str) {
        for character in words.trim_end().chars().chain(['\n']) {
            if self.first_chars < FIRST_CHARS {
                self.first.push(character);
                self.first_chars += 1;
                continue;
            }
            self.last.push_back(character);
            if self.last.len() > LAST_CHARS {
                self.last.pop_front();
                self.left_out += 1;
            }
        }
    }

    fn told(self) -> String {
        let last: String = self.last.into_iter().collect();
        let gap = match self.left_out {
            0 => String::new(),
            count => format!("\n[{count} characters left out here]\n"),
        };
        format!("{}{gap}{last}", self.first).trim_end().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_keeps_its_beginning_and_its_end() {
        let mut output = Output::default();
        (0..5_000).for_each(|number| output.add(&format!("line {number}")));
        let told = output.told();
        assert!(told.starts_with("line 0\nline 1\n") && told.ends_with("line 4999"));
        assert!(told.contains("characters left out here"));
        assert!(told.chars().count() < FIRST_CHARS + LAST_CHARS + 60);
        let mut short = Output::default();
        short.add("only this  ");
        assert_eq!(short.told(), "only this");
    }
}
