use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::Pid;

const POLL: Duration = Duration::from_millis(100);
pub const EXIT_WAIT: Duration = Duration::from_secs(10);
pub const START_WAIT: Duration = Duration::from_secs(10);

pub fn cmdline(pid: Pid) -> Option<Vec<String>> {
    let raw = fs::read(format!("/proc/{}/cmdline", pid.as_raw_nonzero())).ok()?;
    Some(
        raw.split(|byte| *byte == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect(),
    )
}

pub fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL);
    }
}

pub fn exited(pid: Pid) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{}/stat", pid.as_raw_nonzero())) else {
        return true;
    };
    is_zombie(&stat)
}

// The comm field may hold spaces and parentheses; the state follows its last ')'
// (pinned by `tests::a_zombie_counts_as_exited`).
fn is_zombie(stat: &str) -> bool {
    stat.rsplit_once(')')
        .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
}

// Own session and no inherited pipes: an installer waiting on its output must not wait on the tray.
pub fn spawn_detached(exe: &Path, args: &[String]) -> io::Result<()> {
    spawn_detached_child(exe, args).map(drop)
}

pub fn spawn_detached_child(exe: &Path, args: &[String]) -> io::Result<std::process::Child> {
    detached(Command::new(exe).args(args)).spawn()
}

// A plain child stays in its caller's cgroup, which the desktop shows under the caller's name
// (vinoPilot, a terminal); a scope named for the app files it under vinoWhisper. With no user
// systemd it starts plainly.
pub fn spawn_in_app_scope(exe: &Path, args: &[String]) -> io::Result<()> {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return spawn_detached(exe, args);
    };
    if !Path::new(&runtime).join("systemd/private").exists() {
        return spawn_detached(exe, args);
    }
    let mut command = Command::new("systemd-run");
    command
        .args(scope_args(std::process::id()))
        .arg(exe)
        .args(args);
    match detached(&mut command).spawn() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => spawn_detached(exe, args),
        spawned => spawned.map(drop),
    }
}

// The unit name follows the desktop's `app-<app id>-<random>.scope`
// (pinned by `tests::the_scope_is_named_for_the_app`).
fn scope_args(unique: u32) -> Vec<String> {
    vec![
        "--user".to_owned(),
        "--scope".to_owned(),
        "--quiet".to_owned(),
        "--collect".to_owned(),
        "--slice=app.slice".to_owned(),
        format!("--unit=app-{}-{unique}.scope", crate::APP_ID),
        "--".to_owned(),
    ]
}

fn detached(command: &mut Command) -> &mut Command {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: between fork and exec; setsid is async-signal-safe and nothing allocates.
    unsafe {
        command.pre_exec(|| rustix::process::setsid().map(drop).map_err(io::Error::from));
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zombie_counts_as_exited() {
        assert!(is_zombie("4242 (vinowhisper-tr) Z 1 4242"));
        assert!(!is_zombie("4242 (vinowhisper-tr) S 1 4242"));
        assert!(!is_zombie("4242 (a) Z) S 1 4242"));
    }

    #[test]
    fn the_scope_is_named_for_the_app() {
        let args = scope_args(4242);
        assert!(
            args.contains(&"--unit=app-io.github.karanshukla.vinowhisper-4242.scope".to_owned())
        );
        assert!(args.contains(&"--user".to_owned()) && args.contains(&"--scope".to_owned()));
        assert_eq!(args.last().map(String::as_str), Some("--"));
    }

    #[test]
    fn this_process_is_running_and_reads_its_own_cmdline() {
        let me = rustix::process::getpid();
        assert!(!exited(me));
        assert!(!cmdline(me).unwrap().is_empty());
    }

    #[test]
    fn waiting_stops_at_the_deadline() {
        assert!(!wait_until(Duration::from_millis(150), || false));
        assert!(wait_until(Duration::from_secs(5), || true));
    }
}
