//! Running ffmpeg and ffprobe with captured output and cancellation.

use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

pub(super) fn run_command_output_cancellable(
    command: &mut Command,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<Output, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(audio_tool_error)?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "failed to capture audio tool stdout".to_string())?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| "failed to capture audio tool stderr".to_string())?;
    let stdout_reader = thread::spawn(move || {
        let mut buffer = Vec::new();
        stdout.read_to_end(&mut buffer).map(|_| buffer)
    });
    let stderr_reader = thread::spawn(move || {
        let mut buffer = Vec::new();
        stderr.read_to_end(&mut buffer).map(|_| buffer)
    });

    loop {
        if let Err(error) = check_cancelled(is_cancelled) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            return Err(error);
        }
        match child.try_wait().map_err(audio_tool_error)? {
            Some(status) => {
                let stdout = join_output_reader("stdout", stdout_reader)?;
                let stderr = join_output_reader("stderr", stderr_reader)?;
                return Ok(Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            None => thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn join_output_reader(
    stream_name: &str,
    reader: thread::JoinHandle<std::io::Result<Vec<u8>>>,
) -> Result<Vec<u8>, String> {
    reader
        .join()
        .map_err(|_| format!("audio tool {stream_name} reader panicked"))?
        .map_err(audio_tool_error)
}

pub(super) fn check_cancelled(is_cancelled: &mut impl FnMut() -> bool) -> Result<(), String> {
    if is_cancelled() {
        Err("job cancelled".to_string())
    } else {
        Ok(())
    }
}

pub(super) fn command_error(program: &str, stderr: &[u8]) -> String {
    let message = String::from_utf8_lossy(stderr).trim().to_string();
    if message.is_empty() {
        format!("{program} failed while processing audio")
    } else {
        message
    }
}

fn audio_tool_error(error: impl std::fmt::Display) -> String {
    let message = error.to_string();
    if message.contains("No such file or directory") || message.contains("failed to start") {
        format!("{message}. Audio support requires ffmpeg and ffprobe on PATH")
    } else {
        message
    }
}

#[cfg(test)]
mod tests {
    use super::run_command_output_cancellable;
    use std::process::Command;

    #[test]
    fn cancellable_command_drains_large_stdout() {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg("dd if=/dev/zero bs=1024 count=256 2>/dev/null");

        let output = run_command_output_cancellable(&mut command, &mut || false).unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout.len(), 256 * 1024);
    }
}
