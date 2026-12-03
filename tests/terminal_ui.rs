//! Exercise the installed entry point through a pseudo-terminal with no provider settings.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use regex::bytes::Regex;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    mem::MaybeUninit,
    os::fd::{AsRawFd, FromRawFd},
    process::{Child, Command},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);

mod support;
use support::Scratch;

struct Terminal {
    master: File,
    slave: File,
    child: Child,
}

impl Terminal {
    fn launch(work: &Scratch, args: &[&str]) -> io::Result<(Self, [libc::tcflag_t; 4])> {
        let mut master = -1;
        let mut slave = -1;
        let mut size = libc::winsize {
            ws_row: 40,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // openpty supplies two owned descriptors on success.
        if unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        } == -1
        {
            return Err(io::Error::last_os_error());
        }
        // Transfer the returned descriptors to File so error paths also close them.
        let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
        for file in [&master, &slave] {
            // Only the cloned standard streams should be inherited by the child.
            if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
                return Err(io::Error::last_os_error());
            }
        }
        let original = terminal_flags(&slave)?;
        let child = Command::new(env!("CARGO_BIN_EXE_deslop"))
            .args(args)
            .current_dir(&work.0)
            .env_clear()
            .env("PATH", &work.0)
            .env("HOME", &work.0)
            .env("XDG_CONFIG_HOME", work.0.join("config"))
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .stdin(slave.try_clone()?)
            .stdout(slave.try_clone()?)
            .stderr(slave.try_clone()?)
            .spawn()?;
        Ok((
            Self {
                master,
                slave,
                child,
            },
            original,
        ))
    }

    fn send(&mut self, keys: &[u8]) {
        self.master.write_all(keys).unwrap();
    }

    fn read_until(&mut self, marker: &str, strip_ansi: bool) -> Vec<u8> {
        static ANSI: OnceLock<Regex> = OnceLock::new();
        let deadline = Instant::now() + TIMEOUT;
        let mut captured = Vec::new();
        let mut chunk = [0; 8192];
        while Instant::now() < deadline {
            let mut descriptor = libc::pollfd {
                fd: self.master.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // A short deadline lets us report a child that exits before the marker.
            let ready = unsafe { libc::poll(&mut descriptor, 1, 100) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                panic!("polling the terminal: {error}");
            }
            if ready == 0 {
                if self.child.try_wait().unwrap().is_some() {
                    break;
                }
                continue;
            }
            let count = self.master.read(&mut chunk).unwrap();
            if count == 0 {
                break;
            }
            captured.extend_from_slice(&chunk[..count]);
            let visible = if strip_ansi {
                ANSI.get_or_init(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap())
                    .replace_all(&captured, &b""[..])
            } else {
                std::borrow::Cow::Borrowed(captured.as_slice())
            };
            if visible
                .windows(marker.len())
                .any(|bytes| bytes == marker.as_bytes())
            {
                return captured;
            }
        }
        panic!(
            "terminal did not show {marker:?}; child status {:?}; captured tail {:?}",
            self.child.try_wait().unwrap(),
            String::from_utf8_lossy(&captured[captured.len().saturating_sub(2048)..])
        );
    }

    fn wait_for_exit(&mut self) {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "terminal app exited with {status}");
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("terminal app did not quit");
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn terminal_flags(slave: &File) -> io::Result<[libc::tcflag_t; 4]> {
    let mut attributes = MaybeUninit::<libc::termios>::uninit();
    // tcgetattr initializes the termios record on success.
    if unsafe { libc::tcgetattr(slave.as_raw_fd(), attributes.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let attributes = unsafe { attributes.assume_init() };
    Ok([
        attributes.c_iflag,
        attributes.c_oflag,
        attributes.c_cflag,
        attributes.c_lflag,
    ])
}

#[test]
fn setup_edits_a_draft_and_restores_the_terminal_after_help() {
    let work = Scratch::new("terminal");
    let (mut terminal, original) = Terminal::launch(&work, &[]).unwrap();
    let startup = terminal.read_until("Text to edit", true);
    assert!(!String::from_utf8_lossy(&startup).contains("Ghostty"));
    assert!(startup.windows(8).any(|bytes| bytes == b"\x1b[?1049h"));

    terminal.send(b"Offline draft?");
    terminal.read_until("Offline draft?", true);
    terminal.send(b"\x7f.");
    terminal.read_until("Offline draft.", true);

    terminal.send(b"\x1bOP");
    terminal.read_until("Connect a provider", true);
    terminal.send(b"\x1b");
    terminal.read_until("Offline draft.", true);

    terminal.send(b"\x11");
    terminal.read_until("\x1b[?1049l", false);
    terminal.wait_for_exit();
    assert_eq!(terminal_flags(&terminal.slave).unwrap(), original);
}

#[test]
fn explicit_default_audience_overrides_the_saved_audience_in_setup() {
    let work = Scratch::new("terminal");
    let config = work.0.join("config/deslopify-me");
    fs::create_dir_all(&config).unwrap();
    let saved = r#"{"audience":"saved audience marker"}"#;
    let preferences = config.join("settings.json");
    fs::write(&preferences, saved).unwrap();

    for (args, shows_saved_audience) in [(&[][..], true), (&["--audience=source"][..], false)] {
        let (mut terminal, _) = Terminal::launch(&work, args).unwrap();
        terminal.read_until("Run settings", true);
        terminal.send(b"\x1b[Z\r\t");
        let settings = terminal.read_until("Allowed terms", true);
        assert_eq!(
            String::from_utf8_lossy(&settings).contains("saved audience marker"),
            shows_saved_audience,
        );
        terminal.send(b"\x11");
        terminal.wait_for_exit();
    }
    assert_eq!(fs::read_to_string(preferences).unwrap(), saved);
}
