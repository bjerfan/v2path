use std::io;
#[path = "../subscriptions-rs/src/port.rs"]
pub mod feeds;
mod hysteria;
pub mod profiles;
pub mod runtime;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};

fn core(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    command
}

pub fn validate(executable: &Path, config: &Path) -> io::Result<()> {
    let output = core(executable)
        .args(["run", "-test", "-config"])
        .arg(config)
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Xray config check failed ({}): {}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )))
    }
}

/// Owns only the child started by this session, never other Xray processes.
pub struct Session(Child);

impl Session {
    pub fn start(executable: &Path, config: &Path) -> io::Result<Self> {
        validate(executable, config)?;
        core(executable)
            .args(["run", "-config"])
            .arg(config)
            .spawn()
            .map(Self)
    }

    pub fn status(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    pub fn stop(&mut self) -> io::Result<()> {
        if self.status()?.is_none() {
            self.0.kill()?;
            self.0.wait()?;
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
