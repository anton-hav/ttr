//! Runs a command through the shell, in a process group of its own, and reports its output and
//! its end. Each run has threads of its own, so any number run at once.

use std::{
    collections::BTreeMap,
    io::Read,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::Arc,
    thread,
};

/// What a run reports. `run` is the id given to [`spawn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEvent {
    Output { run: u64, text: String },
    Exited { run: u64, exit: Exit },
}

/// How a process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    /// Killed by a signal (Unix).
    Signal(i32),
    /// Waiting for it failed.
    Unknown,
}

impl Exit {
    pub fn success(self) -> bool {
        self == Exit::Code(0)
    }

    fn of(status: ExitStatus) -> Self {
        if let Some(code) = status.code() {
            return Exit::Code(code);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            if let Some(signal) = status.signal() {
                return Exit::Signal(signal);
            }
        }
        Exit::Unknown
    }
}

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Exit::Code(code) => write!(f, "exit {code}"),
            Exit::Signal(signal) => write!(f, "signal {signal}"),
            Exit::Unknown => f.write_str("unknown exit"),
        }
    }
}

/// What to run.
#[derive(Debug, Clone, Copy)]
pub struct Spec<'a> {
    /// The shell and its arguments, such as `sh -c`.
    pub shell: &'a [String],
    pub command: &'a str,
    pub dir: &'a Path,
    pub env: &'a BTreeMap<String, String>,
    pub force_color: bool,
}

pub type Notify = Arc<dyn Fn(RunEvent) + Send + Sync>;

/// Starts the command. Output and the end come to `notify`, the end always last.
/// Returns the process id, for [`stop`].
pub fn spawn(run: u64, spec: Spec, notify: Notify) -> std::io::Result<u32> {
    let (program, args) = spec.shell.split_first().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "the shell setting is empty")
    })?;
    if !spec.dir.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("no such folder: {}", spec.dir.display()),
        ));
    }
    let mut command = Command::new(program);
    command
        .args(args)
        .arg(spec.command)
        .current_dir(spec.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if spec.force_color {
        command.env("FORCE_COLOR", "1").env("CLICOLOR_FORCE", "1");
    }
    command.envs(spec.env);
    own_group(&mut command);
    let mut child = command.spawn()?;
    let pid = child.id();
    #[cfg(windows)]
    job::add(&child);
    let readers = [
        child.stdout.take().map(|out| read_to_end(run, out, notify.clone())),
        child.stderr.take().map(|err| read_to_end(run, err, notify.clone())),
    ];
    thread::spawn(move || {
        let exit = wait(&mut child);
        // Output first: the end is the last thing said about a run. Pipes held open by what
        // the command left running in the background keep it going until they close.
        for reader in readers.into_iter().flatten() {
            let _ = reader.join();
        }
        #[cfg(windows)]
        job::forget(pid);
        notify(RunEvent::Exited { run, exit });
    });
    Ok(pid)
}

fn wait(child: &mut Child) -> Exit {
    child.wait().map_or(Exit::Unknown, Exit::of)
}

fn read_to_end(
    run: u64,
    mut from: impl Read + Send + 'static,
    notify: Notify,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        let mut pending = Vec::new();
        loop {
            match from.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buffer[..n]);
                    let text = decode(&mut pending);
                    if !text.is_empty() {
                        notify(RunEvent::Output { run, text });
                    }
                }
            }
        }
        if !pending.is_empty() {
            notify(RunEvent::Output { run, text: String::from_utf8_lossy(&pending).into_owned() });
        }
    })
}

/// The text of the bytes, leaving a char cut at the end for the next read.
fn decode(pending: &mut Vec<u8>) -> String {
    let mut text = String::new();
    let mut rest: &[u8] = pending;
    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);
                rest = &[];
                break;
            }
            Err(e) => {
                let (valid, after) = rest.split_at(e.valid_up_to());
                text.push_str(std::str::from_utf8(valid).expect("checked as valid"));
                match e.error_len() {
                    // Cut at the end: the rest of the char comes with the next read.
                    None => {
                        rest = after;
                        break;
                    }
                    Some(len) => {
                        text.push(char::REPLACEMENT_CHARACTER);
                        rest = &after[len..];
                    }
                }
            }
        }
    }
    let kept = rest.to_vec();
    *pending = kept;
    text
}

/// Asks the process and everything it started to stop; with `kill`, makes them.
pub fn stop(pid: u32, kill: bool) {
    #[cfg(unix)]
    {
        let signal = if kill { libc::SIGKILL } else { libc::SIGTERM };
        let Ok(group) = i32::try_from(pid) else {
            return;
        };
        // The process group the command leads, so `npm run dev`'s children stop too.
        // SAFETY: kill only sends a signal; a group that is gone gives ESRCH.
        unsafe {
            libc::kill(-group, signal);
        }
    }
    #[cfg(windows)]
    {
        // Windows has no polite stop for a console program it doesn't share a console with:
        // the tree goes either way. The job has all of it; without one, taskkill goes by
        // parents, and misses what Git's sh started, as its exec leaves no parent behind.
        let _ = kill;
        if !job::end(pid) {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// A job object for each run on Windows: what a process starts is in its job too, so the job
/// ends all of it, as a process group does on Unix.
#[cfg(windows)]
mod job {
    use std::{collections::BTreeMap, os::windows::io::AsRawHandle, process::Child, sync::Mutex};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject},
    };

    /// The jobs of the runs, by their processes' ids; a handle as a number, to be `Send`.
    static JOBS: Mutex<BTreeMap<u32, usize>> = Mutex::new(BTreeMap::new());

    /// Puts the process in a job of its own. Without one, stopping goes by parents.
    pub fn add(child: &Child) {
        // SAFETY: the handles are valid: the child's is open while `child` is, and the job's
        // is checked; the job's is closed only by `forget`, or here if it can't be used.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return;
            }
            if AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) == 0 {
                CloseHandle(job);
                return;
            }
            JOBS.lock().unwrap_or_else(|e| e.into_inner()).insert(child.id(), job as usize);
        }
    }

    /// Ends every process in the run's job; false if it has none.
    pub fn end(pid: u32) -> bool {
        let jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a job in the map is open; `forget` takes it out under the same lock.
        jobs.get(&pid).is_some_and(|&job| unsafe { TerminateJobObject(job as HANDLE, 1) != 0 })
    }

    /// Lets the job go when the run is over; what it left running goes on.
    pub fn forget(pid: u32) {
        if let Some(job) = JOBS.lock().unwrap_or_else(|e| e.into_inner()).remove(&pid) {
            // SAFETY: the handle was open, and is out of the map now.
            unsafe {
                CloseHandle(job as HANDLE);
            }
        }
    }
}

#[cfg(unix)]
fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(windows)]
fn own_group(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Mutex, mpsc},
        time::Duration,
    };

    use super::*;

    #[test]
    fn decodes_chars_cut_between_reads() {
        let bytes = "aé".as_bytes();
        let mut pending = bytes[..2].to_vec();
        assert_eq!(decode(&mut pending), "a");
        assert_eq!(pending, [bytes[1]]);
        pending.extend_from_slice(&bytes[2..]);
        assert_eq!(decode(&mut pending), "é");
        assert!(pending.is_empty());
        let mut broken = vec![b'x', 0xff, b'y'];
        assert_eq!(decode(&mut broken), "x\u{fffd}y");
    }

    fn collect() -> (Notify, mpsc::Receiver<RunEvent>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        (Arc::new(move |e| tx.lock().unwrap().send(e).unwrap()), rx)
    }

    /// Everything a run said, until it ended.
    fn run_to_end(rx: &mpsc::Receiver<RunEvent>) -> (String, Exit) {
        let mut text = String::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).expect("the run ends") {
                RunEvent::Output { text: t, .. } => text.push_str(&t),
                RunEvent::Exited { exit, .. } => return (text, exit),
            }
        }
    }

    fn shell() -> Vec<String> {
        crate::Settings::default().shell()
    }

    #[test]
    fn runs_in_the_folder_with_the_env_and_reports_the_exit() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = BTreeMap::new();
        env.insert("TTR_TEST".to_owned(), "hello".to_owned());
        let (notify, rx) = collect();
        let command = if crate::is_cmd(&shell()) {
            "echo %TTR_TEST% & cd & exit 3"
        } else {
            "echo $TTR_TEST; pwd; exit 3"
        };
        let shell = shell();
        let spec = Spec { shell: &shell, command, dir: dir.path(), env: &env, force_color: false };
        spawn(7, spec, notify).unwrap();
        let (text, exit) = run_to_end(&rx);
        assert!(text.contains("hello"), "{text}");
        let name = dir.path().file_name().unwrap().to_string_lossy().into_owned();
        assert!(text.contains(&name), "{text}");
        assert_eq!(exit, Exit::Code(3));
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let (notify, _rx) = collect();
        let shell = shell();
        let env = BTreeMap::new();
        let spec = Spec {
            shell: &shell,
            command: "echo",
            dir: Path::new("/no/such/folder/here"),
            env: &env,
            force_color: false,
        };
        assert!(spawn(1, spec, notify).is_err());
    }

    #[test]
    fn stop_ends_the_whole_group() {
        // A child that would outlive its shell, and keep the pipe open, if only the shell went;
        // and the shell's last command, which it runs in its place.
        let commands = if crate::is_cmd(&shell()) {
            vec!["echo started & ping -n 30 127.0.0.1 >nul"]
        } else {
            vec!["sleep 30 & echo started; wait", "echo started; sleep 30"]
        };
        for command in commands {
            let dir = tempfile::tempdir().unwrap();
            let (notify, rx) = collect();
            let shell = shell();
            let env = BTreeMap::new();
            let spec =
                Spec { shell: &shell, command, dir: dir.path(), env: &env, force_color: false };
            let pid = spawn(2, spec, notify).unwrap();
            match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                RunEvent::Output { text, .. } => assert!(text.contains("started"), "{command}"),
                other => panic!("{command}: {other:?}"),
            }
            let asked = std::time::Instant::now();
            stop(pid, false);
            let (_, exit) = run_to_end(&rx);
            assert!(asked.elapsed() < Duration::from_secs(10), "{command}: {exit:?}");
            #[cfg(unix)]
            assert_eq!(exit, Exit::Signal(libc::SIGTERM), "{command}");
        }
    }
}
