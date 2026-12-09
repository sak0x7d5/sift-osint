//! The browser process, and making sure it never outlives us.
//!
//! Chromium is a tree of processes (browser, GPU, network, one renderer per
//! site). Killing the top one leaves the rest running, so containment is per
//! tree:
//!
//! - **Windows**: the browser is put in a Job Object created with
//!   `KILL_ON_JOB_CLOSE`. Children inherit the job, and the OS closes our job
//!   handle however this process ends -- normal drop, panic, Ctrl-C, or being
//!   killed outright -- which terminates every process in it. Uses the safe
//!   `win32job` wrapper, so the crate stays free of `unsafe`.
//!
//!   Known gap: the process is assigned right after `CreateProcess` returns,
//!   not created suspended (resuming a suspended process needs `unsafe`). A
//!   child spawned in that window would escape the job. Chromium's first child
//!   comes after its own startup, orders of magnitude later than the
//!   assignment; the kill test checks for escapees by profile path.
//! - **Unix**: the browser leads its own process group and the whole group is
//!   sent SIGKILL. If this process is SIGKILLed itself nothing runs, so that
//!   one case can leak on Unix (Linux's PDEATHSIG would need `unsafe`).

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, Command};

#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("could not start the browser at {path}: {source}")]
    Spawn {
        path: String,
        source: std::io::Error,
    },
    #[error("could not contain the browser process: {0}")]
    Containment(String),
    #[error("the browser exited before opening its DevTools endpoint. stderr:\n{0}")]
    ExitedEarly(String),
    #[error("the browser did not open its DevTools endpoint within {0:?}")]
    Timeout(Duration),
}

pub struct BrowserProcess {
    child: Child,
    pid: u32,
    ws_url: String,
    #[cfg(windows)]
    job: Option<win32job::Job>,
}

impl BrowserProcess {
    pub async fn spawn(
        executable: &Path,
        args: &[String],
        launch_timeout: Duration,
    ) -> Result<Self, LaunchError> {
        let mut command = Command::new(executable);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);

        let mut child = command.spawn().map_err(|source| LaunchError::Spawn {
            path: executable.display().to_string(),
            source,
        })?;
        let pid = child.id().unwrap_or_default();

        #[cfg(windows)]
        let job = {
            let job = (|| {
                let mut info = win32job::ExtendedLimitInfo::new();
                info.limit_kill_on_job_close();
                let job = win32job::Job::create_with_limit_info(&info)?;
                let handle = child.raw_handle().map(|h| h as isize).unwrap_or_default();
                job.assign_process(handle)?;
                Ok::<_, win32job::JobError>(job)
            })();
            match job {
                Ok(job) => Some(job),
                Err(e) => {
                    let _ = child.start_kill();
                    return Err(LaunchError::Containment(e.to_string()));
                }
            }
        };

        let stderr = child.stderr.take().expect("stderr is piped");
        let mut lines = BufReader::new(stderr).lines();
        let mut seen = Vec::new();
        let found = tokio::time::timeout(launch_timeout, async {
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(rest) = line.split("DevTools listening on ").nth(1) {
                    return Some(rest.trim().to_string());
                }
                seen.push(line);
            }
            None
        })
        .await;

        let mut process = Self {
            child,
            pid,
            ws_url: String::new(),
            #[cfg(windows)]
            job,
        };
        match found {
            Ok(Some(url)) => process.ws_url = url,
            Ok(None) => {
                process.kill_tree();
                return Err(LaunchError::ExitedEarly(seen.join("\n")));
            }
            Err(_) => {
                process.kill_tree();
                return Err(LaunchError::Timeout(launch_timeout));
            }
        }

        // Keep draining stderr: an unread pipe fills and Chromium blocks on its
        // next log line, which looks exactly like a hung browser.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        Ok(process)
    }

    pub fn ws_url(&self) -> &str {
        &self.ws_url
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Every process in the browser's tree that is still alive.
    pub fn process_ids(&self) -> Vec<u32> {
        #[cfg(windows)]
        {
            self.job
                .as_ref()
                .and_then(|j| j.query_process_id_list().ok())
                .map(|ids| ids.into_iter().map(|id| id as u32).collect())
                .unwrap_or_default()
        }
        #[cfg(unix)]
        {
            process_group_members(self.pid)
        }
    }

    /// Wait for the browser to exit on its own, up to `timeout`.
    pub async fn wait_exit(&mut self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, self.child.wait())
            .await
            .is_ok()
    }

    /// The same, without an async runtime -- for `Drop`.
    pub fn wait_exit_blocking(&mut self, timeout: Duration) -> bool {
        let started = std::time::Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => return true,
                Ok(None) if started.elapsed() >= timeout => return false,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Kill the whole tree. Idempotent.
    pub fn kill_tree(&mut self) {
        #[cfg(windows)]
        {
            // Closing the last handle to a KILL_ON_JOB_CLOSE job terminates
            // every process still in it.
            self.job.take();
        }
        #[cfg(unix)]
        {
            use nix::sys::signal::{Signal, killpg};
            use nix::unistd::Pid;
            if self.pid != 0 {
                let _ = killpg(Pid::from_raw(self.pid as i32), Signal::SIGKILL);
            }
        }
        let _ = self.child.start_kill();
    }
}

impl Drop for BrowserProcess {
    fn drop(&mut self) {
        self.kill_tree();
    }
}

#[cfg(unix)]
fn process_group_members(pgid: u32) -> Vec<u32> {
    let Ok(out) = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,pgid="])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let pid: u32 = it.next()?.parse().ok()?;
            let group: u32 = it.next()?.parse().ok()?;
            (group == pgid).then_some(pid)
        })
        .collect()
}

/// Whether a process id is currently alive, for tests and the probe's
/// post-run check. Spawns the platform's own tool rather than binding the APIs.
pub fn pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
            .unwrap_or(false)
    }
    #[cfg(unix)]
    {
        use nix::sys::signal::kill;
        use nix::unistd::Pid;
        kill(Pid::from_raw(pid as i32), None).is_ok()
    }
}
