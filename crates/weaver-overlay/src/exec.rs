//! Commands and file writes the model asks for (after the user allows them).
//! They run on a worker thread; the report goes back to the model as text.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use crate::actions::{checked_path, PcAction};
use crate::secret::{Prepared, Vault};

/// A command is killed after this long.
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// Output beyond this many characters keeps only its head and tail.
pub const MAX_OUTPUT: usize = 4000;

fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())
}

/// `s` cut to about `max` characters, keeping the start and the end.
pub fn truncate(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_owned();
    }
    let half = max / 2;
    let head: String = s.chars().take(half).collect();
    let tail: String = s.chars().skip(n - half).collect();
    format!("{head}\n… ({} characters cut) …\n{tail}", n - 2 * half)
}

/// Run a `Run` or `WriteFile` action, with the task's secrets put in for
/// their handles; returns the report for the model, secrets masked.
pub fn run(action: &PcAction, vault: &Vault, cancel: &AtomicBool) -> String {
    let report = match action {
        PcAction::Run { cmd, cwd, password, .. } => match vault.prepare(cmd, password.as_deref()) {
            Ok(p) => run_prepared(cmd, &p, cwd.as_deref(), cancel, TIMEOUT),
            Err(e) => format!("Ran: {cmd}\nexit -1\n{e}"),
        },
        PcAction::WriteFile { path, content, .. } => match vault.substitute(content).and_then(|c| write_file(path, c.expose())) {
            Ok(p) => format!("Wrote {p} ({} bytes)", content.len()),
            Err(e) => format!("Writing {path} failed: {e}"),
        },
        other => format!("{} cannot run as a command", other.describe()),
    };
    vault.redact(&report)
}

fn write_file(path: &str, content: &str) -> Result<String, String> {
    let path = checked_path(path, &home())?;
    if let Some(dir) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(path)
}

/// `sh -c cmd` with stdout and stderr captured; killed (with its process
/// group) when `cancel` is set or after `timeout`.
pub fn run_command(cmd: &str, cwd: Option<&str>, cancel: &AtomicBool, timeout: Duration) -> String {
    let plain = Prepared { script: cmd.to_owned(), stdin: None };
    run_prepared(cmd, &plain, cwd, cancel, timeout)
}

/// The process for `p`: `sh -c script`, secrets only on its stdin, never in
/// argv or the environment.
pub fn command(p: &Prepared, dir: &str) -> Command {
    let mut c = Command::new("sh");
    c.arg("-c")
        .arg(&p.script)
        .current_dir(dir)
        .stdin(if p.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    c
}

/// Run `p`; the report names `shown` (the command with handles, never values).
fn run_prepared(shown: &str, p: &Prepared, cwd: Option<&str>, cancel: &AtomicBool, timeout: Duration) -> String {
    let cmd = shown;
    let home = home();
    let dir = match cwd {
        Some("~") => home.clone(),
        Some(c) => c.strip_prefix("~/").map_or_else(|| c.to_owned(), |rest| format!("{home}/{rest}")),
        None => home,
    };
    let mut child = match command(p, &dir).spawn() {
        Ok(c) => c,
        Err(e) => return format!("Ran: {cmd}\nexit -1\ncould not start it in {dir}: {e}"),
    };
    if let (Some(secret), Some(mut stdin)) = (&p.stdin, child.stdin.take()) {
        // A command that exits without reading closes the pipe: not an error.
        let _ = stdin.write_all(secret.expose().as_bytes());
    }
    let (tx, rx) = channel();
    for (i, pipe) in [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)]
        .into_iter()
        .enumerate()
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                // A read error just ends the output early.
                let _ = p.read_to_end(&mut buf);
            }
            let _ = tx.send((i, buf));
        });
    }
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().map_or_else(|| "killed".to_owned(), |c| c.to_string()),
            Ok(None) => {}
            Err(e) => break format!("unknown ({e})"),
        }
        let why = if cancel.load(Ordering::Relaxed) {
            Some("stopped by the user")
        } else if start.elapsed() > timeout {
            Some("timed out")
        } else {
            None
        };
        if let Some(why) = why {
            // The whole group, so a pipeline's children die too.
            let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).status();
            let _ = child.kill();
            let _ = child.wait();
            break format!("killed ({why} after {} s)", start.elapsed().as_secs());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut parts = [Vec::new(), Vec::new()];
    for _ in 0..2 {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok((i, buf)) => parts[i] = buf,
            Err(_) => break,
        }
    }
    let mut out = String::from_utf8_lossy(&parts[0]).into_owned();
    let err = String::from_utf8_lossy(&parts[1]);
    if !err.trim().is_empty() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&err);
    }
    format!("Ran: {cmd}\nexit {status}\n{}", truncate(out.trim_end(), MAX_OUTPUT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_reports_exit_and_both_streams() {
        let r = run_command("echo hi; echo oops >&2; exit 3", Some("/tmp"), &AtomicBool::new(false), TIMEOUT);
        assert_eq!(r, "Ran: echo hi; echo oops >&2; exit 3\nexit 3\nhi\noops");
        let r = run_command("pwd", Some("/tmp"), &AtomicBool::new(false), TIMEOUT);
        assert!(r.ends_with("\n/tmp"), "{r}");
    }

    #[test]
    fn a_cancelled_or_slow_command_is_killed() {
        let t = Instant::now();
        let r = run_command("sleep 30", Some("/tmp"), &AtomicBool::new(true), TIMEOUT);
        assert!(r.contains("killed (stopped by the user"), "{r}");
        let r = run_command("sleep 30 | cat", Some("/tmp"), &AtomicBool::new(false), Duration::from_millis(200));
        assert!(r.contains("timed out"), "{r}");
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn long_output_keeps_head_and_tail() {
        let s: String = (0..10_000).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        let t = truncate(&s, 100);
        assert!(t.starts_with(&s[..50]) && t.ends_with(&s[s.len() - 50..]) && t.contains("characters cut"));
        assert_eq!(truncate("short", 100), "short");
    }

    #[test]
    fn files_are_written_under_tmp_with_parents() {
        let dir = format!("/tmp/weaver-exec-test-{}", std::process::id());
        let path = format!("{dir}/a/b.txt");
        let r = run(&PcAction::WriteFile { path: path.clone(), content: "hey".into(), why: None }, &Vault::default(), &AtomicBool::new(false));
        assert_eq!(r, format!("Wrote {path} (3 bytes)"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hey");
        std::fs::remove_dir_all(dir).unwrap();
        assert!(run(&PcAction::WriteFile { path: "/etc/x".into(), content: String::new(), why: None }, &Vault::default(), &AtomicBool::new(false)).contains("failed"));
    }

    fn vault() -> Vault {
        let mut v = Vault::default();
        v.keep(1, crate::secret::Secret::of("hunter2"));
        v
    }

    #[test]
    fn secrets_reach_the_command_but_never_argv_or_the_report() {
        let v = vault();
        // The value arrives on stdin and is masked in the output.
        let echo = PcAction::Run { cmd: "echo got {{secret:1}}".into(), cwd: Some("/tmp".into()), why: None, password: None };
        assert_eq!(run(&echo, &v, &AtomicBool::new(false)), "Ran: echo got {{secret:1}}\nexit 0\ngot ••••");
        let p = v.prepare("echo {{secret:1}}", None).unwrap();
        let c = command(&p, "/tmp");
        let argv: Vec<_> = std::iter::once(c.get_program()).chain(c.get_args()).map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(argv, ["sh", "-c", "IFS= read -r WEAVER_SECRET_1\necho \"$WEAVER_SECRET_1\""]);
        assert!(c.get_envs().next().is_none(), "nothing secret in the environment");
        // Not exported: neither the shell's /proc/<pid>/environ nor a child's env has it.
        let peek = PcAction::Run {
            cmd: "x={{secret:1}}; tr '\\0' '\\n' </proc/$$/environ | grep -c WEAVER_SECRET; env | grep -c WEAVER_SECRET; echo ${#x}".into(),
            cwd: Some("/tmp".into()),
            why: None,
            password: None,
        };
        assert!(run(&peek, &v, &AtomicBool::new(false)).ends_with("\n0\n0\n7"), "{}", run(&peek, &v, &AtomicBool::new(false)));
        // sudo reads it on stdin: `sudo -S -p ''` and nothing secret in argv.
        let p = v.prepare("sudo apt update", Some("{{secret:1}}")).unwrap();
        let c = command(&p, "/tmp");
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["-c", "sudo -S -p '' apt update"]);
        assert!(!args.iter().any(|a| a.contains("hunter2")) && c.get_envs().next().is_none());
        // The stdin plumbing, with a stand-in that reads it like sudo does.
        let stand_in = Prepared { script: "read pw; echo ${#pw}".into(), stdin: p.stdin.clone() };
        assert_eq!(run_prepared("x", &stand_in, Some("/tmp"), &AtomicBool::new(false), TIMEOUT), "Ran: x\nexit 0\n7");
        // A handle the user never gave fails before anything runs.
        let bad = PcAction::Run { cmd: "echo {{secret:2}}".into(), cwd: None, why: None, password: None };
        assert!(run(&bad, &v, &AtomicBool::new(false)).contains("not a value the user gave"));
    }

    #[test]
    fn file_writes_get_the_value() {
        let path = format!("/tmp/weaver-exec-secret-{}.txt", std::process::id());
        let w = PcAction::WriteFile { path: path.clone(), content: "token={{secret:1}}".into(), why: None };
        assert_eq!(run(&w, &vault(), &AtomicBool::new(false)), format!("Wrote {path} (18 bytes)"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "token=hunter2");
        std::fs::remove_file(path).unwrap();
    }
}
