//! Run a helper program (`systemd-run`, `systemctl`, `pw-dump`) with no
//! input and a bound on its time, as both sessions' units and the mixer do.

use std::{
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

const HELPER_TIMEOUT: Duration = Duration::from_secs(10);

/// Run a helper with no input, within `HELPER_TIMEOUT`.
pub(crate) fn run(program: &Path, arguments: &[String]) -> Result<Vec<u8>, String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    // Drain both pipes while waiting: pw-dump writes far more than a pipe
    // holds, and a full pipe would stop it until the timeout (the Thor,
    // 2026-12-09: 217 KB).
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let stdout = stdout.join().unwrap_or_default();
            let stderr = stderr.join().unwrap_or_default();
            return if status.success() {
                Ok(stdout)
            } else {
                Err(format!(
                    "{} failed with {status}: {}",
                    program.display(),
                    String::from_utf8_lossy(&stderr).trim()
                ))
            };
        }
        if started.elapsed() > HELPER_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{} timed out", program.display()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_that_writes_more_than_a_pipe_holds_finishes() {
        let output = run(
            Path::new("sh"),
            &["-c".to_owned(), "head -c 300000 /dev/zero".to_owned()],
        )
        .unwrap();
        assert_eq!(output.len(), 300_000);
    }
}
