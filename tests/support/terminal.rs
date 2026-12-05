use std::{
    fs::File,
    io::{self, Read, Write},
    mem::MaybeUninit,
    os::fd::{AsRawFd, FromRawFd},
    process::{Child, Command},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);

pub struct Terminal {
    master: File,
    pub slave: File,
    child: Child,
    screen: vt100::Parser,
}

impl Terminal {
    pub fn launch(command: &mut Command) -> io::Result<(Self, [libc::tcflag_t; 4])> {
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
        let child = command
            .stdin(slave.try_clone()?)
            .stdout(slave.try_clone()?)
            .stderr(slave.try_clone()?)
            .spawn()?;
        Ok((
            Self {
                master,
                slave,
                child,
                screen: vt100::Parser::new(size.ws_row, size.ws_col, 0),
            },
            original,
        ))
    }

    pub fn send(&mut self, keys: &[u8]) {
        self.master.write_all(keys).unwrap();
    }

    pub fn set_size(&mut self, columns: u16, rows: u16) {
        let size = libc::winsize {
            ws_row: rows,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // The slave is the terminal whose dimensions the child reads.
        let result = unsafe { libc::ioctl(self.slave.as_raw_fd(), libc::TIOCSWINSZ, &size) };
        assert_eq!(
            result,
            0,
            "resizing test PTY: {}",
            io::Error::last_os_error()
        );
        self.screen.screen_mut().set_size(rows, columns);
    }

    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.set_size(columns, rows);
        // A headless child can have a slave descriptor without a controlling tty.
        let result = unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGWINCH) };
        assert_eq!(
            result,
            0,
            "signaling test child: {}",
            io::Error::last_os_error()
        );
    }

    pub fn read_until(&mut self, marker: &str, on_screen: bool) -> Vec<u8> {
        self.wait_for(marker, on_screen.then_some(true))
    }

    #[allow(dead_code)] // This helper is compiled independently by each PTY test binary.
    pub fn read_until_absent(&mut self, marker: &str) -> Vec<u8> {
        self.wait_for(marker, Some(false))
    }

    fn wait_for(&mut self, marker: &str, visible: Option<bool>) -> Vec<u8> {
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
            self.screen.process(&chunk[..count]);
            let matched = if let Some(visible) = visible {
                // A screen assertion concerns the committed frame, including its modal layers.
                captured.ends_with(b"\x1b[?2026l")
                    && self.screen.screen().contents().contains(marker) == visible
            } else {
                captured
                    .windows(marker.len())
                    .any(|bytes| bytes == marker.as_bytes())
            };
            if matched {
                return captured;
            }
        }
        panic!(
            "terminal did not show {marker:?}; child status {:?}; captured tail {:?}",
            self.child.try_wait().unwrap(),
            String::from_utf8_lossy(&captured[captured.len().saturating_sub(2048)..])
        );
    }

    pub fn wait_for_exit(&mut self) {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "terminal app exited with {status}");
                return;
            }
            // Summary output can exceed the PTY buffer after the alternate screen closes.
            let mut poll = libc::pollfd {
                fd: self.master.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            if unsafe { libc::poll(&mut poll, 1, 10) } > 0 && poll.revents & libc::POLLIN != 0 {
                let _ = self
                    .master
                    .read(&mut [0; 8192])
                    .expect("drain terminal output");
            }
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

pub fn terminal_flags(slave: &File) -> io::Result<[libc::tcflag_t; 4]> {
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
