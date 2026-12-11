//! Cơ chế chống mở trùng ứng dụng (single-instance guard) thuần Rust đa nền tảng:
//! - **Linux / macOS:** Unix domain socket cục bộ (`<runtime_or_data_dir>/zagi-call.sock`).
//!   Instance thứ 2 gửi lệnh `SHOW` rồi thoát êm; instance chính nhận lệnh và nổi cửa sổ chính lên trước.
//! - **Windows:** Win32 Named Mutex (`Local\ZagiCallSingleInstanceMutex`) + auto-reset Named Event
//!   (`Local\ZagiCallShowMainEvent`). Instance thứ 2 báo hiệu Event rồi thoát êm; luồng nền nhẹ ở
//!   instance chính gọi `tray::request_show_main()`.
//!
//! Có thể tắt khi test/debug nhiều bản song song bằng `ZAGI_ALLOW_MULTI_INSTANCE=1`.

use tracing::{debug, info};

/// Giữ tài nguyên khoá single-instance sống xuyên suốt vòng đời tiến trình chính.
pub struct InstanceGuard {
    #[cfg(unix)]
    socket_path: Option<std::path::PathBuf>,
    #[cfg(target_os = "windows")]
    _mutex_handle: usize,
    #[cfg(target_os = "windows")]
    _event_handle: usize,
}

#[cfg(unix)]
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if let Some(p) = self.socket_path.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            if self._event_handle != 0 {
                let _ = CloseHandle(self._event_handle as _);
            }
            if self._mutex_handle != 0 {
                let _ = CloseHandle(self._mutex_handle as _);
            }
        }
    }
}

/// Thử chiếm quyền instance duy nhất:
/// - `Some(guard)`: đây là instance chính — giữ `guard` sống đến khi app thoát.
/// - `None`: đã có một instance Zagi Call khác đang chạy và đã được yêu cầu nổi cửa sổ lên;
///   caller nên thoát tiến trình hiện tại với mã 0.
pub fn acquire_or_activate() -> Option<InstanceGuard> {
    if std::env::var("ZAGI_ALLOW_MULTI_INSTANCE").ok().as_deref() == Some("1")
        || crate::selftest::is_headless_self_test()
    {
        return Some(InstanceGuard {
            #[cfg(unix)]
            socket_path: None,
            #[cfg(target_os = "windows")]
            _mutex_handle: 0,
            #[cfg(target_os = "windows")]
            _event_handle: 0,
        });
    }

    #[cfg(unix)]
    {
        acquire_unix()
    }
    #[cfg(target_os = "windows")]
    {
        acquire_windows()
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        Some(InstanceGuard {})
    }
}

#[cfg(unix)]
fn unix_socket_path() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        let p = std::path::PathBuf::from(dir);
        if p.is_dir() {
            return p.join("zagi-call.sock");
        }
    }
    let dir = super::window_state::shell_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("zagi-call.sock")
}

#[cfg(unix)]
fn acquire_unix() -> Option<InstanceGuard> {
    use std::io::{Read as _, Write as _};
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::Duration;

    let sock_path = unix_socket_path();

    // 1) Nếu đã có instance đang lắng nghe -> gửi lệnh SHOW và thoát gọn.
    if let Ok(mut stream) = UnixStream::connect(&sock_path) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = stream.write_all(b"SHOW\n");
        let _ = stream.flush();
        info!("[single-instance] Đã gửi tín hiệu kích hoạt tới tiến trình Zagi Call đang chạy");
        return None;
    }

    // 2) Không kết nối được (socket cũ mồ côi sau crash) -> dọn và bind mới.
    if sock_path.exists() {
        let _ = std::fs::remove_file(&sock_path);
    }
    let listener = match UnixListener::bind(&sock_path) {
        Ok(l) => l,
        Err(e) => {
            debug!("[single-instance] Không bind được socket {:?}: {e} — bỏ qua guard", sock_path);
            return Some(InstanceGuard { socket_path: None });
        }
    };
    let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));

    std::thread::Builder::new()
        .name("zagi-call-single-instance".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
                let mut buf = [0u8; 32];
                let n = stream.read(&mut buf).unwrap_or(0);
                let cmd = std::str::from_utf8(&buf[..n]).unwrap_or("").trim();
                if cmd.is_empty() || cmd.eq_ignore_ascii_case("SHOW") {
                    super::tray::request_show_main();
                }
            }
        })
        .ok();

    Some(InstanceGuard {
        socket_path: Some(sock_path),
    })
}

#[cfg(target_os = "windows")]
fn acquire_windows() -> Option<InstanceGuard> {
    use std::ptr;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
        WaitForSingleObject,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let mutex_name = to_wide("Local\\ZagiCallSingleInstanceMutex_v1");
    let event_name = to_wide("Local\\ZagiCallShowMainEvent_v1");

    let mutex = unsafe { CreateMutexW(ptr::null(), 1, mutex_name.as_ptr()) };
    if mutex.is_null() {
        debug!("[single-instance] CreateMutexW thất bại — bỏ qua guard");
        return Some(InstanceGuard {
            _mutex_handle: 0,
            _event_handle: 0,
        });
    }

    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        let ev = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr()) };
        if !ev.is_null() {
            unsafe {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
        }
        unsafe {
            let _ = CloseHandle(mutex);
        }
        info!("[single-instance] Đã kích hoạt cửa sổ Zagi Call đang chạy sẵn");
        return None;
    }

    let event = unsafe { CreateEventW(ptr::null(), 0, 0, event_name.as_ptr()) };
    if !event.is_null() {
        let ev_raw = event as usize;
        let _ = std::thread::Builder::new()
            .name("zagi-call-single-instance".into())
            .spawn(move || loop {
                let r = unsafe { WaitForSingleObject(ev_raw as _, INFINITE) };
                if r == WAIT_OBJECT_0 {
                    super::tray::request_show_main();
                } else {
                    break;
                }
            });
    }

    Some(InstanceGuard {
        _mutex_handle: mutex as usize,
        _event_handle: event as usize,
    })
}
