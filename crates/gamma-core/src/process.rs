//! Starting other programs the same way on every platform.
//!
//! On Windows a console program started by a process that has no console of
//! its own (the desktop app, the hub) opens a console window, which flashes
//! on the user's desktop for every git, Python or engine run. [`command`]
//! and [`quiet`] give such a program no window; a process started from a
//! terminal keeps sharing that terminal, as on Unix.
//!
//! [`spawn_detached`] starts a program that outlives this one (the hub): on
//! Unix in its own process group, on Windows without a console and without
//! the handles of this process. Windows hands every inheritable handle to a
//! child, so a hub started by `gamma` from a script kept the script's output
//! pipe open, and the script waited for it forever.

use std::ffi::OsStr;
use std::process::{Child, Command};

/// `Command::new(program)`, quiet on Windows (see [`quiet`]).
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut c = Command::new(program);
    quiet(&mut c);
    c
}

/// Give the program no console window of its own when this process has no
/// console (Windows); nothing elsewhere. For a `tokio::process::Command`,
/// pass `cmd.as_std_mut()`.
pub fn quiet(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if !win::has_console() {
            c.creation_flags(win::CREATE_NO_WINDOW);
        }
    }
    c
}

/// Start a program that runs on after this one ends, with no part in this
/// process's terminal or pipes (set its standard streams first).
pub fn spawn_detached(c: &mut Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
        c.spawn()
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(win::DETACHED_PROCESS | win::CREATE_NEW_PROCESS_GROUP);
        win::without_inherited_std_handles(|| c.spawn())
    }
    #[cfg(not(any(unix, windows)))]
    {
        c.spawn()
    }
}

#[cfg(windows)]
mod win {
    pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    pub const DETACHED_PROCESS: u32 = 0x0000_0008;
    pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const HANDLE_FLAG_INHERIT: u32 = 0x1;
    // STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE: (DWORD)-10, -11, -12
    const STD_HANDLES: [u32; 3] = [-10i32 as u32, -11i32 as u32, -12i32 as u32];

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleWindow() -> isize;
        fn GetStdHandle(which: u32) -> isize;
        fn GetHandleInformation(handle: isize, flags: *mut u32) -> i32;
        fn SetHandleInformation(handle: isize, mask: u32, flags: u32) -> i32;
    }

    pub fn has_console() -> bool {
        // SAFETY: no arguments; returns a window handle or null
        unsafe { GetConsoleWindow() != 0 }
    }

    /// Run `f` (a spawn) with this process's standard handles made
    /// non-inheritable, then give them back their flags: the child then gets
    /// only the handles its own `Stdio` settings name.
    pub fn without_inherited_std_handles<T>(f: impl FnOnce() -> T) -> T {
        let mut saved = Vec::new();
        for which in STD_HANDLES {
            // SAFETY: plain Win32 calls on this process's own standard handles; invalid or null
            // handles are skipped, and every flag changed is restored below
            unsafe {
                let h = GetStdHandle(which);
                if h == 0 || h == -1 {
                    continue;
                }
                let mut flags = 0u32;
                if GetHandleInformation(h, &mut flags) != 0
                    && flags & HANDLE_FLAG_INHERIT != 0
                    && SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) != 0
                {
                    saved.push(h);
                }
            }
        }
        let out = f();
        for h in saved {
            // SAFETY: as above
            unsafe {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_command_runs_and_its_output_is_read() {
        let (prog, args): (&str, &[&str]) = if cfg!(windows) {
            ("cmd", &["/C", "echo hello"])
        } else {
            ("sh", &["-c", "echo hello"])
        };
        let out = command(prog).args(args).output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hello");
    }

    #[test]
    fn a_detached_program_does_not_hold_the_pipe_of_its_parent() {
        // a child of this test starts a long-running grandchild detached; the test reads the
        // child's output to its end, which comes only if the grandchild did not take the pipe
        let exe = std::env::current_exe().unwrap();
        if std::env::var("GAMMA_DETACH_TEST_ROLE").as_deref() == Ok("parent") {
            let (prog, args): (&str, &[&str]) = if cfg!(windows) {
                ("cmd", &["/C", "ping -n 30 127.0.0.1 >NUL"])
            } else {
                ("sleep", &["30"])
            };
            let mut c = Command::new(prog);
            c.args(args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            // (left running on purpose: this process ends while it runs; the test below ends it)
            #[allow(clippy::zombie_processes)]
            let grandchild = spawn_detached(&mut c).unwrap();
            println!("started {}", grandchild.id());
            return;
        }
        let t0 = std::time::Instant::now();
        let out = Command::new(exe)
            .args([
                "--exact",
                "process::tests::a_detached_program_does_not_hold_the_pipe_of_its_parent",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("GAMMA_DETACH_TEST_ROLE", "parent")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{text}");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(20),
            "the output pipe stayed open for {:?}",
            t0.elapsed()
        );
        if let Some(pid) = text.lines().find_map(|l| l.trim().strip_prefix("started ")) {
            let _ = if cfg!(windows) {
                Command::new("taskkill")
                    .args(["/F", "/T", "/PID", pid])
                    .output()
            } else {
                Command::new("kill").arg(pid).output()
            };
        }
    }
}
