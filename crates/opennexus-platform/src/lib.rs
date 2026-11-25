//! OS shims: the only crate allowed `unsafe`, apart from `load_precompiled` in opennexus-plugin-host.

#![allow(unsafe_code)]

#[cfg(windows)]
pub fn foreground_pid() -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: both calls take/return plain handles and integers; a null HWND is handled,
    // and `pid` is a valid out-pointer for the duration of the call.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (pid != 0).then_some(pid)
    }
}

#[cfg(windows)]
pub fn current_thread_id() -> u32 {
    // SAFETY: no arguments, no preconditions.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// Calls `after` after each dispatched message; returns on [`quit_message_loop`].
#[cfg(windows)]
pub fn run_message_loop(mut after: impl FnMut()) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, TranslateMessage};
    // SAFETY: `msg` is a valid, writable MSG; a null HWND means "any window of this thread".
    // GetMessageW returns 0 on WM_QUIT and -1 on error, both of which end the loop.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            after();
        }
    }
}

#[cfg(windows)]
pub fn quit_message_loop(thread_id: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
    // SAFETY: posting WM_QUIT with zero params to a thread id has no memory-safety requirements;
    // failure (thread gone) is harmless.
    unsafe {
        PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
    }
}

/// Lets a GUI-subsystem binary print to the terminal that started it. Returns whether it attached.
#[cfg(windows)]
pub fn attach_parent_console() -> bool {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: plain FFI call with a documented constant; failure (no parent console, or
    // already attached) is reported through the return value and is harmless.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 }
}

#[cfg(windows)]
pub fn wake_message_loop(thread_id: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_NULL};
    // SAFETY: as quit_message_loop; WM_NULL with zero params is a no-op message.
    unsafe {
        PostThreadMessageW(thread_id, WM_NULL, 0, 0);
    }
}

/// Makes [`run_message_loop`] also call `after` every `ms` milliseconds, for changes no message reports.
#[cfg(windows)]
pub fn start_loop_timer(ms: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;
    // SAFETY: a null HWND with no callback creates a thread timer that only posts WM_TIMER
    // (dispatching it is a no-op); failure returns 0 and is harmless.
    unsafe {
        SetTimer(std::ptr::null_mut(), 0, ms, None);
    }
}

/// Settings → Personalization → Colors → "Choose your default Windows mode".
/// A missing value (older Windows) means dark.
#[cfg(windows)]
pub fn light_tray_area() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("SystemUsesLightTheme");
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    // SAFETY: `key` and `name` are NUL-terminated UTF-16 strings that outlive the call; with
    // RRF_RT_REG_DWORD the function writes at most `len` (4) bytes into `value`.
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut len,
        )
    };
    err == 0 && value != 0
}

/// Needed before WinRT calls such as the media session API; harmless if already initialised.
#[cfg(windows)]
pub fn init_winrt_mta() {
    use windows_sys::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    // SAFETY: plain FFI call with a valid enum value; an "already initialised" HRESULT is fine.
    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
    }
}

/// Pages still in use fault back in, so this only trims what is idle.
#[cfg(windows)]
pub fn trim_working_set() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    // SAFETY: GetCurrentProcess returns a pseudo-handle valid for this call; (usize::MAX, usize::MAX)
    // is the documented "trim as much as possible" request.
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Windows: Settings → Accessibility → Visual effects → "Animation effects".
#[cfg(windows)]
pub fn system_reduced_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut enabled: windows_sys::core::BOOL = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through `pvparam`, which points at a
    // live, writable BOOL for the duration of the call; uiparam and fwinini must be 0.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0) };
    ok != 0 && enabled == 0
}

/// Reads GNOME's `enable-animations` too: the portal's standard `reduced-motion` does not follow it.
/// Cached for 2 s, since the studio asks every frame.
#[cfg(target_os = "linux")]
pub fn system_reduced_motion() -> bool {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = *cache
        && at.elapsed() < Duration::from_secs(2)
    {
        return v;
    }
    let v = portal::reduced_motion();
    *cache = Some((Instant::now(), v));
    v
}

/// KDE and most others theme their panels by the portal's `color-scheme`. GNOME's top bar stays
/// dark in either scheme, so there it is always false.
#[cfg(target_os = "linux")]
pub fn light_tray_area() -> bool {
    let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("GNOME"));
    !gnome && portal::prefers_light()
}

#[cfg(target_os = "linux")]
mod portal {
    use zbus::zvariant::{OwnedValue, Value};

    /// `Settings.Read` wraps the value in one variant more than `ReadOne`, which portal v1 lacks.
    fn read(conn: &zbus::blocking::Connection, ns: &str, key: &str) -> Option<OwnedValue> {
        conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "Read",
            &(ns, key),
        )
        .ok()?
        .body()
        .deserialize()
        .ok()
    }

    fn inner<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
        match v {
            Value::Value(x) => inner(x),
            x => x,
        }
    }

    /// `color-scheme`: 0 no preference, 1 dark, 2 light. The connection is kept, since the tray asks
    /// every 2 s.
    pub fn prefers_light() -> bool {
        use std::sync::OnceLock;
        static CONN: OnceLock<Option<zbus::blocking::Connection>> = OnceLock::new();
        let Some(conn) = CONN.get_or_init(|| zbus::blocking::Connection::session().ok()) else {
            return false;
        };
        read(conn, "org.freedesktop.appearance", "color-scheme")
            .is_some_and(|v| matches!(inner(&v), Value::U32(2)))
    }

    pub fn reduced_motion() -> bool {
        let Ok(conn) = zbus::blocking::Connection::session() else {
            return false;
        };
        let standard = read(&conn, "org.freedesktop.appearance", "reduced-motion")
            .is_some_and(|v| matches!(inner(&v), Value::U32(1)));
        let gnome_off = read(&conn, "org.gnome.desktop.interface", "enable-animations")
            .is_some_and(|v| matches!(inner(&v), Value::Bool(false)));
        standard || gnome_off
    }
}

/// Newer macOS keeps it in `com.apple.Accessibility`, older releases in `com.apple.universalaccess`.
/// Cached for 2 s, since the studio asks every frame.
#[cfg(target_os = "macos")]
pub fn system_reduced_motion() -> bool {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use objc2_core_foundation::{
        CFBoolean, CFNumber, CFPreferencesAppSynchronize, CFPreferencesCopyAppValue, CFString,
    };
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = *cache
        && at.elapsed() < Duration::from_secs(2)
    {
        return v;
    }
    let on = |domain: &'static str, key: &'static str| {
        let domain = CFString::from_static_str(domain);
        // Drop the process-wide preference cache so a change in System Settings is seen.
        CFPreferencesAppSynchronize(&domain);
        CFPreferencesCopyAppValue(&CFString::from_static_str(key), &domain).is_some_and(|v| {
            match v.downcast::<CFBoolean>() {
                Ok(b) => b.as_bool(),
                Err(v) => v
                    .downcast::<CFNumber>()
                    .ok()
                    .and_then(|n| n.as_i64())
                    .is_some_and(|n| n != 0),
            }
        })
    };
    let v = on("com.apple.Accessibility", "ReduceMotionEnabled")
        || on("com.apple.universalaccess", "reduceMotion");
    *cache = Some((Instant::now(), v));
    v
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn system_reduced_motion() -> bool {
    false
}

/// On Windows, `open` 5.4.5 tries PowerShell's `Invoke-Item` first, which exits 0 without showing a
/// folder, so run `explorer.exe` directly. It needs an absolute path with backslashes.
pub fn open_folder(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let abs = std::path::absolute(dir)?;
        let path = abs.to_string_lossy().replace('/', "\\");
        std::process::Command::new("explorer.exe")
            .arg(path)
            .spawn()
            .map(drop)
    }
    #[cfg(not(windows))]
    {
        open::that_detached(dir)
    }
}

/// Same functions as the Win32 loop above, so the tray code is shared.
#[cfg(target_os = "macos")]
mod mac_loop {
    use std::sync::atomic::{AtomicBool, Ordering};

    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType,
    };
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint};

    static QUIT: AtomicBool = AtomicBool::new(false);
    /// Set once `init_app` created NSApp; before that a wake has nothing to wake.
    static READY: AtomicBool = AtomicBool::new(false);

    /// Any non-zero value: macOS has one main thread, and the tray reads 0 as "not started".
    pub fn current_thread_id() -> u32 {
        1
    }

    /// Menu-bar-only app (no Dock icon). NSApp must exist before the tray icon is created.
    pub fn init_app() {
        let mtm = MainThreadMarker::new().expect("the tray runs on the main thread");
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        READY.store(true, Ordering::Release);
    }

    /// Whichever thread first touches AppKit's event machinery owns it, and the Now Playing widget's
    /// AppleScript thread does. If it gets there first, AppKit traps in
    /// `_NSAssertMainEventQueueIsCurrentEventQueue`, so claim it on the main thread before others start.
    pub fn claim_event_queue() {
        init_app();
        let mtm = MainThreadMarker::new().expect("main thread");
        // SAFETY: NSDefaultRunLoopMode is an immutable framework constant.
        let mode = unsafe { NSDefaultRunLoopMode };
        let _ = NSApplication::sharedApplication(mtm).nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(&NSDate::distantPast()),
            mode,
            false,
        );
    }

    pub fn run_message_loop(mut after: impl FnMut()) {
        init_app();
        let mtm = MainThreadMarker::new().expect("main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.finishLaunching();
        let forever = NSDate::distantFuture();
        // SAFETY: NSDefaultRunLoopMode is an immutable framework constant.
        let mode = unsafe { NSDefaultRunLoopMode };
        while !QUIT.load(Ordering::Acquire) {
            if let Some(ev) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&forever),
                mode,
                true,
            ) {
                app.sendEvent(&ev);
            }
            after();
        }
    }

    /// Callable from any thread: Apple documents `postEvent:atStart:` as usable from subthreads.
    pub fn wake_message_loop(_thread_id: u32) {
        if !READY.load(Ordering::Acquire) {
            return;
        }
        let Some(ev) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::new(0.0, 0.0),
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            0,
            0,
            0,
        ) else {
            return;
        };
        // SAFETY: the marker is only used to fetch the existing NSApp (READY: `init_app` already
        // created it on the main thread, so nothing is created here), and posting is thread-safe.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        NSApplication::sharedApplication(mtm).postEvent_atStart(&ev, false);
    }

    pub fn quit_message_loop(thread_id: u32) {
        QUIT.store(true, Ordering::Release);
        wake_message_loop(thread_id);
    }
}
#[cfg(target_os = "macos")]
pub use mac_loop::{
    claim_event_queue, current_thread_id, init_app, quit_message_loop, run_message_loop, wake_message_loop,
};

/// `number` is the OSA error, e.g. -1712 timed out, -1743 not authorized.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleScriptError {
    pub number: i64,
    pub message: String,
}

#[cfg(target_os = "macos")]
impl std::fmt::Display for AppleScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.number)
    }
}

/// Run in-process: about 100x cheaper than spawning `osascript` for each media poll.
#[cfg(target_os = "macos")]
#[derive(Debug)]
pub struct AppleScript(objc2::rc::Retained<objc2_foundation::NSAppleScript>);

#[cfg(target_os = "macos")]
impl AppleScript {
    pub fn new(source: &str) -> Option<Self> {
        use objc2::AllocAnyThread;
        use objc2_foundation::{NSAppleScript, NSString};
        NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(source)).map(Self)
    }

    /// Empty for no result. The first run that talks to an app triggers macOS's Automation consent prompt.
    pub fn run(&self) -> Result<String, AppleScriptError> {
        use objc2::msg_send;
        use objc2::rc::Retained;
        use objc2_foundation::{NSAppleEventDescriptor, NSDictionary, NSNumber, NSString};
        let mut error: Option<Retained<NSDictionary<NSString>>> = None;
        // SAFETY: the selector takes an `NSDictionary **` out-slot and returns NULL on failure.
        // Called by hand because objc2-foundation 0.3.2 declares the return non-null and panics on
        // NULL, which aborts the daemon. `self.0` stays on the thread that created it (not `Send`).
        let result: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![&*self.0, executeAndReturnError: Some(&mut error)] };
        match (result, error) {
            (Some(r), _) => Ok(r.stringValue().map(|s| s.to_string()).unwrap_or_default()),
            (None, e) => {
                let get = |k: &str| e.as_ref()?.objectForKey(&NSString::from_str(k));
                let message = get("NSAppleScriptErrorMessage")
                    .and_then(|m| m.downcast::<NSString>().ok())
                    .map_or_else(|| "AppleScript failed".into(), |m| m.to_string());
                let number = get("NSAppleScriptErrorNumber")
                    .and_then(|n| n.downcast::<NSNumber>().ok())
                    .map_or(0, |n| n.as_i64());
                Err(AppleScriptError { number, message })
            }
        }
    }
}

/// hidapi's macOS write waits about 0.37 ms per report, so a frame (121 reports) took 45-50 ms.
/// Queueing them all and waiting once takes 15.5 ms.
#[cfg(target_os = "macos")]
pub use mac_hid::{HidOutput, reset_hid_manager};

#[cfg(target_os = "macos")]
mod mac_hid {
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::time::{Duration, Instant};

    use objc2_core_foundation::{CFIndex, CFRetained, CFRunLoop, CFString};
    use objc2_io_kit::{
        IOHIDDevice, IOHIDReportType, IOObjectRelease, IORegistryEntryIDMatching, IOReturn,
        IOServiceGetMatchingService, kIOMainPortDefault,
    };

    /// IOKit takes the per-report timeout in milliseconds, although its type says seconds.
    const REPORT_TIMEOUT_MS: f64 = 1000.0;
    /// The longest a whole write waits for its completions.
    const WRITE_CAP: Duration = Duration::from_secs(5);
    /// A private run-loop mode, so waiting runs only our own completions.
    const MODE: &str = "io.github.s0nn1.opennexus.hid-output";

    // Links the hidapi C library that declares `hid_exit`.
    use hidapi as _;

    unsafe extern "C" {
        fn hid_exit() -> std::ffi::c_int;
    }

    /// Drop hidapi's global IOHIDManager so the next enumeration builds a fresh one: the old one was seen
    /// to miss a strip plugged in after the daemon started. The next `hid_init` resets opens to exclusive.
    pub fn reset_hid_manager() {
        // SAFETY: frees hidapi's global manager, which is unsynchronised and tied to the thread that made it
        // (libusb/hidapi#666). Only the device thread uses hidapi, with no device open.
        unsafe {
            hid_exit();
        }
    }

    #[derive(Debug)]
    pub struct HidOutput(CFRetained<IOHIDDevice>);

    // SAFETY: IOHIDDevice is a CF object (thread-safe retain/release); `write_reports`
    // schedules it on the calling thread's run loop for the duration of each call only.
    unsafe impl Send for HidOutput {}

    struct Pending {
        buf: Box<[u8]>,
        done: usize,
        error: IOReturn,
    }

    unsafe extern "C-unwind" fn completed(
        context: *mut c_void,
        result: IOReturn,
        _sender: *mut c_void,
        _kind: IOHIDReportType,
        _id: u32,
        _report: NonNull<u8>,
        _len: CFIndex,
    ) {
        // SAFETY: `context` is the `Pending` that `write_reports` keeps alive (or leaks) until
        // every queued report has completed; callbacks run on that thread's run loop.
        let p = unsafe { &mut *context.cast::<Pending>() };
        p.done += 1;
        if result != 0 && p.error == 0 {
            p.error = result;
        }
    }

    impl HidOutput {
        /// `registry_id` is the number in hidapi's macOS path, `DevSrvsID:<id>`. `None` if the device is gone
        /// or can't be opened.
        pub fn open(registry_id: u64) -> Option<Self> {
            // SAFETY: the matching dictionary comes from IOKit (a mutable dictionary is a
            // dictionary) and is consumed by the call; the returned service is released below
            // after IOHIDDeviceCreate took its own reference.
            let service = unsafe {
                let matching = IORegistryEntryIDMatching(registry_id)?;
                IOServiceGetMatchingService(kIOMainPortDefault, Some(CFRetained::cast_unchecked(matching)))
            };
            if service == 0 {
                return None;
            }
            let dev = IOHIDDevice::new(None, service);
            IOObjectRelease(service);
            let dev = dev?;
            (dev.open(0) == 0).then_some(Self(dev))
        }

        /// Each `report_len` chunk of `buf` starts with its report id. Returns the first IOKit
        /// error, or -1 if not all reports completed within `WRITE_CAP`.
        pub fn write_reports(&self, buf: &[u8], report_len: usize) -> Result<(), IOReturn> {
            let Some(run_loop) = CFRunLoop::current() else {
                return Err(-1);
            };
            let mode = CFString::from_static_str(MODE);
            let pending = Box::into_raw(Box::new(Pending {
                buf: buf.into(),
                done: 0,
                error: 0,
            }));
            // SAFETY: scheduled on this thread's run loop in a private mode; unscheduled below.
            unsafe { self.0.schedule_with_run_loop(&run_loop, &mode) };
            let mut queued = 0;
            let mut error = 0;
            // SAFETY: `pending` stays valid until all `queued` completions arrived (or leaks);
            // each report points into its buffer, which never moves (boxed slice).
            unsafe {
                for chunk in (*pending).buf.chunks(report_len) {
                    let r = self.0.set_report_with_callback(
                        IOHIDReportType::Output,
                        CFIndex::from(chunk[0]),
                        NonNull::new(chunk.as_ptr().cast_mut()).expect("slice pointer"),
                        chunk.len() as CFIndex,
                        REPORT_TIMEOUT_MS,
                        Some(completed),
                        pending.cast(),
                    );
                    if r != 0 {
                        error = r;
                        break;
                    }
                    queued += 1;
                }
            }
            let start = Instant::now();
            // SAFETY: reads `pending` between run-loop turns, on the thread its callbacks run on.
            while unsafe { (*pending).done } < queued && start.elapsed() < WRITE_CAP {
                CFRunLoop::run_in_mode(Some(&mode), 0.1, true);
            }
            // SAFETY: as above; unscheduling on the same run loop and mode.
            unsafe { self.0.unschedule_from_run_loop(&run_loop, &mode) };
            // SAFETY: `pending` came from Box::into_raw above.
            let p = unsafe { Box::from_raw(pending) };
            if p.done < queued {
                // Reports still in flight may touch the buffer and context: never free them.
                Box::leak(p);
                return Err(-1);
            }
            match (error, p.error) {
                (0, 0) => Ok(()),
                (0, e) | (e, _) => Err(e),
            }
        }
    }

    impl Drop for HidOutput {
        fn drop(&mut self) {
            self.0.close(0);
        }
    }
}

#[cfg(not(windows))]
pub fn trim_working_set() {}

/// CGWindowList works from any thread; NSWorkspace's `frontmostApplication` needs a main run loop, which
/// `--no-tray` lacks. An app in front with no window reads as the owner of the next window down.
#[cfg(target_os = "macos")]
pub fn foreground_pid() -> Option<u32> {
    use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
    use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID};
    let list = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    // SAFETY: CGWindowListCopyWindowInfo documents its result as an array of dictionaries
    // with CFString keys; values are read as CFType and downcast with checks.
    let list: CFRetained<CFArray<CFDictionary<CFString, CFType>>> =
        unsafe { CFRetained::cast_unchecked(list) };
    let layer = CFString::from_static_str("kCGWindowLayer");
    let pid = CFString::from_static_str("kCGWindowOwnerPID");
    let int =
        |d: &CFDictionary<CFString, CFType>, k: &CFString| d.get(k)?.downcast::<CFNumber>().ok()?.as_i32();
    let front = list.iter().find(|d| int(d, &layer) == Some(0))?;
    int(&front, &pid).and_then(|p| u32::try_from(p).ok())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn foreground_pid() -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn does_not_crash() {
        let _ = super::foreground_pid();
        let _ = super::system_reduced_motion();
    }
}
