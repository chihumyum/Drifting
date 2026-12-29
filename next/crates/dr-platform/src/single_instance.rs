//! One running copy per user.
//!
//! - **macOS**: Launch Services already keeps one copy of a bundle running
//!   and sends a second launch's links to the first through
//!   `on_open_urls`, so every process is the primary. (`cargo run` outside a
//!   bundle may start several; that is a development convenience.)
//! - **Windows**: the first process holds a named mutex,
//!   `Local\<instance name>.instance` (the bundle id, plus the development
//!   profile when there is one). A later one finds it taken, sends its
//!   arguments over a named pipe, `\\.\pipe\<instance name>.instance.<session>`,
//!   lets the first take the foreground, and exits. The primary reads each
//!   message on a background thread and hands the arguments on (to
//!   `DeepLinks::push_args`, which keeps only our links).
//!   A primary that has begun to quit ([`set_leaving`], the named event
//!   `Local\<instance name>.instance.leaving`) opens no window any more, and
//!   one ended from the Task Manager never reads its message, so a later
//!   launch waits for it to go and becomes the primary itself.
//!
//! The pipe takes local clients only, uses the default security descriptor
//! (only this user, administrators and SYSTEM may write), and is created with
//! `FILE_FLAG_FIRST_PIPE_INSTANCE`, so another process cannot squat on the
//! name ahead of the primary. Messages are bounded JSON:
//! `{"drifting.instance":1,"args":[…]}`.
//!
//! Headless launches must not come here: `drifting --mcp --connection <file>`
//! (the external-Agent contract, simplifications.md item 15) is routed in
//! `main` before this, or it would be forwarded to the window and exit.
//!
//! The idea follows Zed's `windows_only_instance.rs`; that file is GPL, so
//! nothing was copied. Only `cargo check --target x86_64-pc-windows-msvc`
//! runs on a Mac; the CI Windows job runs the tests.

// The message format is tested everywhere; only Windows sends it.
#![cfg_attr(not(windows), allow(dead_code))]

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::identity::Identity;

pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
const MESSAGE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Message {
    #[serde(rename = "drifting.instance")]
    version: u32,
    args: Vec<String>,
}

pub(crate) fn encode(args: &[String]) -> Option<Vec<u8>> {
    let bytes = serde_json::to_vec(&Message {
        version: MESSAGE_VERSION,
        args: args.to_vec(),
    })
    .ok()?;
    (bytes.len() <= MAX_MESSAGE_BYTES).then_some(bytes)
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.len() > MAX_MESSAGE_BYTES {
        return None;
    }
    let message: Message = serde_json::from_slice(bytes).ok()?;
    (message.version == MESSAGE_VERSION).then_some(message.args)
}

pub enum Instance {
    /// Carry on starting up.
    Primary(Primary),
    /// Another copy is running and has these arguments; exit now.
    Forwarded,
    /// Another copy is running but did not take the message; exit anyway
    /// rather than open a second window on the same library.
    ForwardFailed,
}

impl Instance {
    pub fn primary(self) -> Option<Primary> {
        match self {
            Self::Primary(primary) => Some(primary),
            Self::Forwarded | Self::ForwardFailed => None,
        }
    }
}

/// The primary's side: call `listen` once the app can take arguments.
pub struct Primary {
    #[cfg(windows)]
    pipe: windows_impl::PipeName,
}

impl Primary {
    /// Delivers each later launch's arguments to `on_args`, on a background
    /// thread. Does nothing on macOS, where links arrive through GPUI.
    pub fn listen(self, on_args: impl Fn(Vec<String>) + Send + 'static) {
        #[cfg(windows)]
        windows_impl::listen(self.pipe, on_args);
        #[cfg(not(windows))]
        drop(on_args);
    }
}

/// Says that this process, when it is the primary, is quitting (or, after a
/// quit that could not be prepared, that it stays): launches from now on
/// wait for it to go instead of handing it their arguments.
pub fn set_leaving(leaving: bool) {
    #[cfg(windows)]
    windows_impl::set_leaving(leaving);
    #[cfg(not(windows))]
    let _ = leaving;
}

/// What a later launch can do about the copy that is running.
trait Running {
    /// Becomes the primary, when that copy has gone.
    fn take_over(&mut self) -> bool;
    fn is_leaving(&mut self) -> bool;
    /// Hands it the arguments; false when it did not take them now.
    fn send(&mut self) -> bool;
    /// Whether it goes within `time` of having been handed them.
    fn goes_within(&mut self, time: Duration) -> bool;
    fn pause(&mut self, time: Duration);
}

#[derive(Debug, PartialEq, Eq)]
enum Settled {
    TookOver,
    Forwarded,
    Failed,
}

const STEP: Duration = Duration::from_millis(50);
/// The primary may be between two pipe instances, or still starting.
const SEND_TRIES: u32 = 20;
/// A process ended from the Task Manager is gone within about 0.3 s.
const AFTER_SENDING: Duration = Duration::from_secs(1);
/// Quitting with an update waits for Defender to read the installer: 23 s on
/// a busy machine.
const LONGEST_QUIT: Duration = Duration::from_secs(60);

fn settle(running: &mut impl Running) -> Settled {
    let (mut waited, mut refused) = (Duration::ZERO, 0);
    while waited < LONGEST_QUIT {
        if running.take_over() {
            return Settled::TookOver;
        }
        if !running.is_leaving() {
            if running.send() {
                if !running.goes_within(AFTER_SENDING) && !running.is_leaving() {
                    return Settled::Forwarded;
                }
            } else {
                refused += 1;
                if refused == SEND_TRIES {
                    break;
                }
            }
        }
        running.pause(STEP);
        waited += STEP;
    }
    Settled::Failed
}

/// Becomes the primary, or forwards `args` (without the program name) to it.
pub fn acquire(identity: &Identity, args: &[String]) -> Instance {
    #[cfg(windows)]
    {
        windows_impl::acquire(identity, args)
    }
    #[cfg(not(windows))]
    {
        let _ = (identity, args);
        Instance::Primary(Primary {})
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::sync::OnceLock;

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_MORE_DATA, ERROR_PIPE_CONNECTED, GENERIC_WRITE,
        GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE,
        OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
        PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
    };
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, GetCurrentProcessId, OpenEventW, OpenProcess,
        PROCESS_SYNCHRONIZE, ResetEvent, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
        WaitForSingleObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use windows::core::PCWSTR;

    use super::{Instance, MAX_MESSAGE_BYTES, Primary, Running, Settled, decode, encode, settle};
    use crate::identity::Identity;

    /// The mutex lives as long as the process; the OS releases it on exit.
    static MUTEX: OnceLock<isize> = OnceLock::new();
    /// The primary's event, set while it is quitting; it goes with the
    /// process too.
    static LEAVING: OnceLock<isize> = OnceLock::new();

    pub(super) struct PipeName(Vec<u16>);

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn pipe_name(identity: &Identity) -> PipeName {
        let mut session = 0_u32;
        // SAFETY: `session` is a valid out-pointer.
        let _ = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
        PipeName(wide(&format!(
            r"\\.\pipe\{}.instance.{session}",
            identity.instance_name()
        )))
    }

    fn leaving_name(identity: &Identity) -> Vec<u16> {
        wide(&format!(
            r"Local\{}.instance.leaving",
            identity.instance_name()
        ))
    }

    /// Takes the mutex; false when another process has it.
    fn claim(identity: &Identity) -> bool {
        let name = wide(&format!(r"Local\{}.instance", identity.instance_name()));
        // SAFETY: `name` is NUL-terminated and outlives the call.
        let mutex = unsafe { CreateMutexW(None, true, PCWSTR::from_raw(name.as_ptr())) };
        // SAFETY: reads this thread's last error right after the call.
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        match mutex {
            Ok(handle) if !already => {
                let _ = MUTEX.set(handle.0 as isize);
            }
            Ok(handle) => {
                // SAFETY: our own handle to the existing mutex.
                let _ = unsafe { CloseHandle(handle) };
                return false;
            }
            // Without a mutex there is no way to tell; carry on alone.
            Err(_) => {}
        }
        let name = leaving_name(identity);
        // SAFETY: `name` is NUL-terminated and outlives the call; the event
        // stays open for as long as the process lives.
        unsafe {
            if let Ok(event) = CreateEventW(None, true, false, PCWSTR::from_raw(name.as_ptr())) {
                // A launch looking at the last primary's still held it open.
                let _ = ResetEvent(event);
                let _ = LEAVING.set(event.0 as isize);
            }
        }
        true
    }

    pub(super) fn set_leaving(leaving: bool) {
        let Some(event) = LEAVING.get() else {
            return;
        };
        let event = HANDLE(*event as *mut _);
        // SAFETY: the primary's own event, never closed.
        let _ = unsafe {
            if leaving {
                SetEvent(event)
            } else {
                ResetEvent(event)
            }
        };
    }

    pub(super) fn acquire(identity: &Identity, args: &[String]) -> Instance {
        let primary = || {
            Instance::Primary(Primary {
                pipe: pipe_name(identity),
            })
        };
        if claim(identity) {
            return primary();
        }
        let Some(message) = encode(args) else {
            return Instance::ForwardFailed;
        };
        // Let the primary bring its window forward; this process got the
        // foreground from the user's click.
        // SAFETY: no pointers involved.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let mut running = Other {
            identity,
            pipe: pipe_name(identity),
            message,
            process: None,
        };
        let settled = settle(&mut running);
        if let Some(process) = running.process {
            // SAFETY: our own handle, not used again.
            let _ = unsafe { CloseHandle(process) };
        }
        match settled {
            Settled::TookOver => primary(),
            Settled::Forwarded => Instance::Forwarded,
            Settled::Failed => Instance::ForwardFailed,
        }
    }

    /// The copy that holds the mutex.
    struct Other<'a> {
        identity: &'a Identity,
        pipe: PipeName,
        message: Vec<u8>,
        /// Its process, once it has been handed the arguments.
        process: Option<HANDLE>,
    }

    impl Running for Other<'_> {
        fn take_over(&mut self) -> bool {
            claim(self.identity)
        }

        fn is_leaving(&mut self) -> bool {
            let name = leaving_name(self.identity);
            // SAFETY: `name` is NUL-terminated and outlives the call; the
            // handle is closed here.
            unsafe {
                let Ok(event) = OpenEventW(
                    SYNCHRONIZATION_SYNCHRONIZE,
                    false,
                    PCWSTR::from_raw(name.as_ptr()),
                ) else {
                    return false;
                };
                let set = WaitForSingleObject(event, 0) == WAIT_OBJECT_0;
                let _ = CloseHandle(event);
                set
            }
        }

        fn send(&mut self) -> bool {
            // SAFETY: the name is NUL-terminated and outlives the calls; the
            // pipe's handle is closed below, the process's in `acquire` or
            // when another takes its place.
            unsafe {
                let Ok(handle) = CreateFileW(
                    PCWSTR::from_raw(self.pipe.0.as_ptr()),
                    GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    None,
                ) else {
                    let _ = WaitNamedPipeW(PCWSTR::from_raw(self.pipe.0.as_ptr()), 100);
                    return false;
                };
                let mut pid = 0_u32;
                let process = GetNamedPipeServerProcessId(handle, &mut pid)
                    .and_then(|()| OpenProcess(PROCESS_SYNCHRONIZE, false, pid))
                    .ok();
                if let Some(before) = std::mem::replace(&mut self.process, process) {
                    let _ = CloseHandle(before);
                }
                let mut written = 0_u32;
                let sent = WriteFile(handle, Some(&self.message), Some(&mut written), None).is_ok()
                    && written as usize == self.message.len();
                let _ = CloseHandle(handle);
                sent
            }
        }

        fn goes_within(&mut self, time: std::time::Duration) -> bool {
            // SAFETY: our own handle to that process.
            self.process.is_some_and(|process| unsafe {
                WaitForSingleObject(process, time.as_millis() as u32) == WAIT_OBJECT_0
            })
        }

        fn pause(&mut self, time: std::time::Duration) {
            std::thread::sleep(time);
        }
    }

    pub(super) fn listen(pipe: PipeName, on_args: impl Fn(Vec<String>) + Send + 'static) {
        let spawned = std::thread::Builder::new()
            .name("single-instance".into())
            .spawn(move || {
                let mut first = true;
                loop {
                    let mode = if first {
                        PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE
                    } else {
                        PIPE_ACCESS_INBOUND
                    };
                    // SAFETY: the name is NUL-terminated and outlives the call.
                    let handle = unsafe {
                        CreateNamedPipeW(
                            PCWSTR::from_raw(pipe.0.as_ptr()),
                            mode,
                            PIPE_TYPE_MESSAGE
                                | PIPE_READMODE_MESSAGE
                                | PIPE_WAIT
                                | PIPE_REJECT_REMOTE_CLIENTS,
                            PIPE_UNLIMITED_INSTANCES,
                            0,
                            MAX_MESSAGE_BYTES as u32,
                            0,
                            None,
                        )
                    };
                    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
                        tracing::warn!("single-instance pipe could not be created");
                        return;
                    }
                    first = false;
                    if let Some(args) = receive(handle).and_then(|bytes| decode(&bytes)) {
                        on_args(args);
                    }
                    // SAFETY: our own pipe handle.
                    unsafe {
                        let _ = DisconnectNamedPipe(handle);
                        let _ = CloseHandle(handle);
                    }
                }
            });
        if spawned.is_err() {
            tracing::warn!("single-instance listener could not start");
        }
    }

    /// One message, at most `MAX_MESSAGE_BYTES`.
    fn receive(handle: HANDLE) -> Option<Vec<u8>> {
        // SAFETY: `handle` is a valid pipe; the client may connect first.
        let connected = unsafe { ConnectNamedPipe(handle, None) };
        if let Err(error) = connected
            && error.code() != ERROR_PIPE_CONNECTED.to_hresult()
        {
            return None;
        }
        let mut message = Vec::new();
        let mut buffer = vec![0_u8; 16 * 1024];
        loop {
            let mut read = 0_u32;
            // SAFETY: `buffer` is valid for its length; `read` is an out-pointer.
            let result = unsafe { ReadFile(handle, Some(&mut buffer), Some(&mut read), None) };
            message.extend_from_slice(&buffer[..read as usize]);
            if message.len() > MAX_MESSAGE_BYTES {
                return None;
            }
            match result {
                Ok(()) => return Some(message),
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => continue,
                Err(_) => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_and_reject_anything_else() {
        let args = vec!["drifting://open/a".to_owned(), "--flag".to_owned()];
        assert_eq!(decode(&encode(&args).unwrap()), Some(args));
        assert_eq!(decode(b"not json"), None);
        assert_eq!(decode(br#"{"drifting.instance":2,"args":[]}"#), None);
        assert_eq!(decode(br#"{"args":["x"]}"#), None);
        assert!(encode(&["x".repeat(MAX_MESSAGE_BYTES)]).is_none());
    }

    /// The running copy, by what happens to it over time.
    #[derive(Default)]
    struct Copy {
        now: Duration,
        goes_at: Option<Duration>,
        /// Begins to quit, and (a quit that could not be prepared) stays.
        leaves: Option<(Duration, Option<Duration>)>,
        listens_from: Duration,
        handed: Vec<Duration>,
    }

    impl Running for Copy {
        fn take_over(&mut self) -> bool {
            self.goes_at.is_some_and(|at| self.now >= at)
        }
        fn is_leaving(&mut self) -> bool {
            self.leaves.is_some_and(|(from, until)| {
                self.now >= from && until.is_none_or(|until| self.now < until)
            })
        }
        fn send(&mut self) -> bool {
            let took = self.now >= self.listens_from;
            if took {
                self.handed.push(self.now);
            }
            took
        }
        fn goes_within(&mut self, time: Duration) -> bool {
            match self.goes_at {
                Some(at) if at <= self.now + time => {
                    self.now = self.now.max(at);
                    true
                }
                _ => {
                    self.now += time;
                    false
                }
            }
        }
        fn pause(&mut self, time: Duration) {
            self.now += time;
        }
    }

    /// X-wnd-6: opening the app again right after quitting it opens it.
    #[test]
    fn a_launch_waits_for_a_copy_that_is_going_and_takes_its_place() {
        let ms = Duration::from_millis;
        // Quitting: nothing is handed to it, and its place is taken.
        let mut quitting = Copy {
            leaves: Some((ms(0), None)),
            goes_at: Some(ms(3600)),
            ..Copy::default()
        };
        assert_eq!(settle(&mut quitting), Settled::TookOver);
        assert!(quitting.handed.is_empty());
        // Ended from the Task Manager: its pipe still took the message.
        let mut ended = Copy {
            goes_at: Some(ms(300)),
            ..Copy::default()
        };
        assert_eq!(settle(&mut ended), Settled::TookOver);
        // It began to quit just as it was handed the arguments.
        let mut turning = Copy {
            leaves: Some((ms(10), None)),
            goes_at: Some(ms(5000)),
            ..Copy::default()
        };
        assert_eq!(settle(&mut turning), Settled::TookOver);
        // The quit could not be prepared: it stays, and gets them.
        let mut staying = Copy {
            leaves: Some((ms(0), Some(ms(2000)))),
            ..Copy::default()
        };
        assert_eq!(settle(&mut staying), Settled::Forwarded);
        assert_eq!(staying.handed, [ms(2000)]);
    }

    #[test]
    fn a_launch_hands_its_arguments_to_the_running_copy() {
        let ms = Duration::from_millis;
        let mut running = Copy::default();
        assert_eq!(settle(&mut running), Settled::Forwarded);
        assert_eq!(running.handed.len(), 1);
        let mut starting = Copy {
            listens_from: ms(400),
            ..Copy::default()
        };
        assert_eq!(settle(&mut starting), Settled::Forwarded);
        let mut deaf = Copy {
            listens_from: ms(600_000),
            ..Copy::default()
        };
        assert_eq!(settle(&mut deaf), Settled::Failed);
        assert!(deaf.now < ms(2000), "a launch does not hang about");
    }

    #[cfg(not(windows))]
    #[test]
    fn every_process_is_the_primary_outside_windows() {
        assert!(
            acquire(&crate::identity::DEVELOPMENT, &[])
                .primary()
                .is_some()
        );
    }
}
