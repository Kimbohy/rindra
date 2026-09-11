//! One control request per disposable child. A valid response is only accepted
//! after a clean exit, including teardown of the native module.
use rindra_protocol::{self as wire, Reply, Request};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, io, sync::mpsc, thread};

pub fn request(path: &Path, message: Request, timeout: Duration) -> Result<Reply, String> {
    run(command(path)?, message, timeout)
}

pub(super) fn command(path: &Path) -> Result<Command, String> {
    let worker = env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(format!("rindra-worker{}", env::consts::EXE_SUFFIX));
    if !worker.is_file() {
        return Err(format!(
            "Missing {}. Build both binaries with cargo build --locked --workspace.",
            worker.display()
        ));
    }
    let mut command = Command::new(worker);
    command.arg(path);
    Ok(command)
}

fn run(mut command: Command, message: Request, timeout: Duration) -> Result<Reply, String> {
    let deadline = Instant::now() + timeout;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Cannot start worker: {e}"))?;
    let result = exchange(&mut child, message, deadline);
    if result.is_err() {
        // Also reap on setup failures and malformed responses.
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn exchange(child: &mut Child, message: Request, deadline: Instant) -> Result<Reply, String> {
    let stdin = child.stdin.take().ok_or("Missing worker input")?;
    let stdout = child.stdout.take().ok_or("Missing worker output")?;
    let (tx, rx) = mpsc::sync_channel(1);
    // Drain concurrently. A large factory response can exceed the pipe buffer.
    // Limit the wait even if a plugin leaves a descendant holding a pipe open.
    thread::Builder::new()
        .name("Rindra worker control".into())
        .spawn(move || {
            let result: io::Result<Reply> =
                wire::send(stdin, &message).and_then(|()| wire::receive(stdout));
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err(format!("Worker exited unexpectedly ({status})."));
            }
            break;
        }
        if Instant::now() >= deadline {
            return Err("Worker timed out and was stopped.".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    match rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "Worker control channel failed or timed out.")?
        .map_err(|e| format!("Invalid worker reply: {e}"))?
    {
        Reply::Failed(reason) => Err(reason),
        reply => Ok(reply),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn child(script: &str, ms: u64) -> Result<Reply, String> {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        run(cmd, Request::Scan, Duration::from_millis(ms))
    }

    #[test]
    fn reports_a_crash_even_if_an_apparently_valid_reply_was_sent() {
        let result = child(
            r#"cat >/dev/null; printf 'RIN\001\016\000\000\000{"Classes":[]}'; kill -KILL $$"#,
            2000,
        );
        assert!(result.unwrap_err().contains("exited unexpectedly"));
    }

    #[test]
    fn kills_a_stalled_child_and_accepts_another_request() {
        let before = Instant::now();
        assert!(
            child("exec sleep 30", 100)
                .unwrap_err()
                .contains("timed out")
        );
        assert!(before.elapsed() < Duration::from_secs(5));
        assert!(
            child("cat >/dev/null; printf 'junk'", 2000)
                .unwrap_err()
                .contains("Invalid worker reply")
        );
        let reply = child(
            r#"cat >/dev/null; printf 'RIN\001\016\000\000\000{"Classes":[]}'"#,
            2000,
        )
        .unwrap();
        assert_eq!(reply, Reply::Classes(vec![]));
    }
}
