//! Running a Windows tool with a time limit (05 §7.3).

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug)]
pub(crate) enum RunError {
    Start(std::io::Error),
    /// The tool did not finish in time and was stopped.
    Timeout,
}

/// Runs a program without a window and returns its exit code.
pub(crate) fn run(program: &Path, args: &[&str], limit: Duration) -> Result<i32, RunError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(RunError::Start)?;
    let started = Instant::now();
    loop {
        match child.try_wait().map_err(RunError::Start)? {
            Some(status) => return Ok(status.code().unwrap_or(-1)),
            None if started.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::Timeout);
            }
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}
