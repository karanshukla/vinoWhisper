use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use rustix::process::{Pid, Signal, kill_process, set_parent_process_death_signal};
use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::app::Command;
use crate::protocol;
use crate::settings::{self, EchoCancel, Source};

const PROGRAM: &str = "vinowhisper-caption";
pub const DICTATE: &str = "vinowhisper-dictate";

const STDERR_TAIL: usize = 8;

// The installer can start the tray before it links the commands
// (pinned by `tests::a_command_linked_after_the_tray_started_is_found`).
#[derive(Default)]
pub struct Programs {
    pub caption: Option<PathBuf>,
    pub dictate: Option<PathBuf>,
    pub server: Option<PathBuf>,
}

impl Programs {
    pub fn find_missing(&mut self, explicit: Option<&Path>) {
        if self.caption.is_none() || self.dictate.is_none() || self.server.is_none() {
            self.find_missing_in(explicit, &search_dirs());
        }
    }

    fn find_missing_in(&mut self, explicit: Option<&Path>, dirs: &[PathBuf]) {
        let named = explicit.map(Path::to_path_buf).or_else(caption_from_env);
        let beside = named.as_deref().and_then(Path::parent);
        let sibling = |name| {
            find_in(
                beside.into_iter().chain(dirs.iter().map(PathBuf::as_path)),
                name,
            )
        };
        self.dictate = self.dictate.take().or_else(|| sibling(DICTATE));
        self.server = self.server.take().or_else(|| sibling(SERVER));
        self.caption = self
            .caption
            .take()
            .or_else(|| named.clone())
            .or_else(|| find_in(dirs.iter().map(PathBuf::as_path), PROGRAM));
    }
}

pub fn find_caption(explicit: Option<&Path>) -> Option<PathBuf> {
    let mut programs = Programs::default();
    programs.find_missing(explicit);
    programs.caption
}

fn caption_from_env() -> Option<PathBuf> {
    std::env::var_os("VINOWHISPER_CAPTION")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    dirs.push(settings::home().join(".local/bin"));
    dirs.extend(
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf)),
    );
    dirs
}

fn find_in<'a>(dirs: impl IntoIterator<Item = &'a Path>, name: &str) -> Option<PathBuf> {
    dirs.into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

pub fn not_found_message() -> String {
    format!(
        "{PROGRAM} was not found. Install vinoWhisper (pip install vinowhisper && \
         vinowhisper-setup), or specify its path with vinowhisper-tray --caption PATH."
    )
}

pub const SERVER: &str = "vinowhisper-server";

// Blocks until the server has stopped; the next connection starts it again.
pub fn stop_server(program: Option<&Path>) {
    let program = program.unwrap_or(Path::new(SERVER));
    match Process::new(program)
        .arg("--stop")
        .stdin(Stdio::null())
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!(
            "[vinowhisper-tray] {SERVER} --stop failed ({status}); run it by hand to pick up \
             the new settings"
        ),
        Err(err) => eprintln!(
            "[vinowhisper-tray] could not run {} ({err}); run {SERVER} --stop to pick up \
             the new settings",
            program.display()
        ),
    }
}

pub struct Session {
    pub generation: u64,
    pid: Pid,
    stopping: bool,
}

pub struct Exit {
    pub success: bool,
    pub status: String,
    pub stderr: Vec<String>,
}

pub struct Child {
    pub pid: Pid,
    pub stdin: Option<ChildStdin>,
}

// Main thread only: the parent-death signal fires when the spawning thread exits.
pub fn spawn(
    mut process: Process,
    label: &'static str,
    line: impl Fn(&str) -> bool + Send + 'static,
    exited: impl FnOnce(Exit) + Send + 'static,
) -> io::Result<Child> {
    process.stdout(Stdio::piped()).stderr(Stdio::piped());
    // SAFETY: between fork and exec; prctl is async-signal-safe and nothing allocates.
    unsafe {
        process.pre_exec(|| {
            set_parent_process_death_signal(Some(Signal::TERM)).map_err(io::Error::from)
        });
    }
    let mut child = process.spawn()?;
    let pid = Pid::from_child(&child);
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");

    let tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL)));
    let stderr_reader = {
        let tail = Arc::clone(&tail);
        thread::Builder::new()
            .name(format!("{label}-stderr"))
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    eprintln!("[{label}] {line}");
                    let mut tail = tail.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    if tail.len() == STDERR_TAIL {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
            })?
    };

    thread::Builder::new()
        .name(format!("{label}-stdout"))
        .spawn(move || {
            for text in BufReader::new(stdout).lines().map_while(Result::ok) {
                if !line(&text) {
                    break;
                }
            }
            let status = child.wait();
            let _ = stderr_reader.join();
            let stderr = tail
                .lock()
                .map(|tail| {
                    tail.iter()
                        .filter(|line| !line.trim().is_empty())
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            exited(Exit {
                success: status.as_ref().is_ok_and(|status| status.success()),
                status: status.map_or_else(|err| err.to_string(), |status| status.to_string()),
                stderr,
            });
        })?;

    Ok(Child { pid, stdin })
}

fn caption_args(source: Source, transcript: bool, echo: EchoCancel) -> Vec<&'static str> {
    let mut args = vec!["--json", "--source", source.as_arg()];
    if transcript {
        args.push("--transcript");
    }
    // Only two-lane sessions have an echo to cancel.
    if source == Source::Both {
        args.extend(["--echo-cancel", echo.as_arg()]);
    }
    args
}

impl Session {
    // Main thread only, see `spawn`.
    pub fn start(
        program: &Path,
        source: Source,
        transcript: bool,
        echo: EchoCancel,
        generation: u64,
        tx: Sender<Command>,
    ) -> io::Result<Session> {
        let mut process = Process::new(program);
        process
            .args(caption_args(source, transcript, echo))
            .stdin(Stdio::null());
        let events = tx.clone();
        let child = spawn(
            process,
            "caption",
            move |line| match protocol::parse(line) {
                Some(event) => events.send(Command::Caption { generation, event }).is_ok(),
                None => true,
            },
            move |exit| {
                let _ = tx.send(Command::CaptionExited {
                    generation,
                    success: exit.success,
                    status: exit.status,
                    stderr: exit.stderr,
                });
            },
        )?;
        Ok(Session {
            generation,
            pid: child.pid,
            stopping: false,
        })
    }

    pub fn interrupt(&mut self) {
        self.stopping = true;
        let _ = kill_process(self.pid, Signal::INT);
    }

    pub fn kill(&self) {
        let _ = kill_process(self.pid, Signal::KILL);
    }

    pub fn stopping(&self) -> bool {
        self.stopping
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_linked_after_the_tray_started_is_found() {
        let dir = std::env::temp_dir().join(format!("vinowhisper-programs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dirs = [dir.clone()];
        let mut programs = Programs::default();
        programs.find_missing_in(None, &dirs);
        assert!(programs.caption.is_none() && programs.dictate.is_none());
        for name in [PROGRAM, DICTATE, SERVER] {
            let path = dir.join(name);
            std::fs::write(&path, "").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        programs.find_missing_in(None, &dirs);
        assert_eq!(programs.caption, Some(dir.join(PROGRAM)));
        assert_eq!(programs.dictate, Some(dir.join(DICTATE)));
        assert_eq!(programs.server, Some(dir.join(SERVER)));
        std::fs::remove_dir_all(&dir).unwrap();
        programs.find_missing_in(None, &dirs);
        assert_eq!(programs.caption, Some(dir.join(PROGRAM)), "kept once found");
    }

    #[test]
    fn the_transcript_flag_is_only_passed_when_asked_for() {
        assert_eq!(
            caption_args(Source::Mic, false, EchoCancel::Auto),
            ["--json", "--source", "mic"]
        );
        assert_eq!(
            caption_args(Source::Output, true, EchoCancel::Auto),
            ["--json", "--source", "output", "--transcript"]
        );
    }

    #[test]
    fn echo_cancellation_is_passed_only_for_two_lane_sessions() {
        assert_eq!(
            caption_args(Source::Both, false, EchoCancel::Off),
            ["--json", "--source", "both", "--echo-cancel", "off"]
        );
    }
}
