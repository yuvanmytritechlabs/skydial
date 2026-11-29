//! The only module containing `unsafe`. Thin safe wrappers over Win32.
//! A window handle is passed around as a plain `isize` (`Hwnd`) so callers stay Win32-free.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromRect,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect,
    HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PostMessageW, RegisterWindowMessageW, STYLESTRUCT, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, WINDOWPOS, WM_DISPLAYCHANGE, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOUSEACTIVATE,
    WM_NCDESTROY, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_STYLECHANGING,
    WM_TIMECHANGE, WM_WINDOWPOSCHANGING, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use windows::core::w;

use crate::placement::Rect;
pub use crate::settings::PinMode;

pub type Hwnd = isize;

/// Event bits collected by the subclass proc, read with [`take_events`].
pub const EVT_MOVED: u32 = 1;
pub const EVT_RESUME: u32 = 2;
pub const EVT_DISPLAY: u32 = 4;
/// Clock or local time zone changed (repaint only).
pub const EVT_TIME: u32 = 8;
/// A second instance asked this one to show itself.
pub const EVT_SHOW: u32 = 16;
/// Right mouse button released over the widget (open the context menu).
pub const EVT_CONTEXT: u32 = 32;

static MODE: AtomicU8 = AtomicU8::new(0);
/// While set (add panel open) the Desktop hooks let the window activate and rise.
static INTERACTIVE: AtomicBool = AtomicBool::new(false);
/// True between WM_ENTERSIZEMOVE and WM_EXITSIZEMOVE (a drag is in progress).
static MOVING: AtomicBool = AtomicBool::new(false);
/// Registered message a second instance posts to the running one's widget window.
static SHOW_MSG: OnceLock<u32> = OnceLock::new();
static EVENTS: AtomicU32 = AtomicU32::new(0);
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
const SUBCLASS_ID: usize = 0x534b_5944;
/// Frame styles winit leaves on undecorated windows. Some old Intel GL drivers offset the
/// presented surface by the style-derived frame, so the widget must not carry them.
const FRAME_BITS: u32 =
    WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_THICKFRAME.0;

fn popup_style(style: u32) -> u32 {
    (style & !FRAME_BITS) | WS_POPUP.0
}

pub fn current_mode() -> PinMode {
    match MODE.load(Ordering::SeqCst) {
        1 => PinMode::OnTop,
        _ => PinMode::Desktop,
    }
}

pub fn moving() -> bool {
    MOVING.load(Ordering::SeqCst)
}

/// Returns and clears the pending window events.
pub fn take_events() -> u32 {
    EVENTS.swap(0, Ordering::SeqCst)
}

fn post_event(bit: u32) {
    EVENTS.fetch_or(bit, Ordering::SeqCst);
    if let Some(w) = WAKE.get() {
        w();
    }
}

fn hw(h: Hwnd) -> HWND {
    HWND(h as *mut c_void)
}

fn err(e: windows::core::Error) -> String {
    format!("{e}")
}

const FLAGS_KEEP: windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS =
    windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS(
        SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0,
    );

fn to_rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// Subclass proc: keeps the tool-window styles, reports move/power/time/display events, and in
/// Desktop mode keeps the window at the bottom of the Z order and refuses click activation.
unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg != 0 && SHOW_MSG.get() == Some(&msg) {
        post_event(EVT_SHOW);
        return LRESULT(0);
    }
    match msg {
        WM_STYLECHANGING => {
            let ss = lparam.0 as *mut STYLESTRUCT;
            if !ss.is_null() && wparam.0 as i32 == GWL_EXSTYLE.0 {
                // SAFETY: for WM_STYLECHANGING lParam points to a valid STYLESTRUCT that the
                // system lets us modify for the duration of this message.
                unsafe {
                    (*ss).styleNew = ((*ss).styleNew | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
                }
            } else if !ss.is_null() && wparam.0 as i32 == GWL_STYLE.0 {
                // SAFETY: as above.
                unsafe {
                    (*ss).styleNew = popup_style((*ss).styleNew);
                }
            }
        }
        WM_NCDESTROY => {
            // SAFETY: removing our own subclass from the window being destroyed.
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
            }
        }
        WM_ENTERSIZEMOVE => MOVING.store(true, Ordering::SeqCst),
        WM_EXITSIZEMOVE => {
            MOVING.store(false, Ordering::SeqCst);
            post_event(EVT_MOVED);
        }
        WM_POWERBROADCAST => {
            if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC || wparam.0 as u32 == PBT_APMRESUMESUSPEND
            {
                post_event(EVT_RESUME | EVT_TIME);
            }
        }
        WM_TIMECHANGE | WM_SETTINGCHANGE => post_event(EVT_TIME),
        WM_DISPLAYCHANGE => post_event(EVT_DISPLAY),
        // Seen here rather than through egui, which loses the pointer after a native menu closes
        // and gives child widgets (the empty-state button) the click.
        WM_RBUTTONUP => post_event(EVT_CONTEXT),
        _ => {}
    }
    if current_mode() == PinMode::Desktop && !INTERACTIVE.load(Ordering::SeqCst) {
        if msg == WM_WINDOWPOSCHANGING {
            let pos = lparam.0 as *mut WINDOWPOS;
            if !pos.is_null() {
                // SAFETY: for WM_WINDOWPOSCHANGING lParam points to a valid WINDOWPOS that the
                // system lets us modify for the duration of this message.
                unsafe {
                    (*pos).hwndInsertAfter = HWND_BOTTOM;
                    (*pos).flags &= !SWP_NOZORDER;
                }
            }
        } else if msg == WM_MOUSEACTIVATE {
            return LRESULT(3); // MA_NOACTIVATE
        }
    }
    // SAFETY: forwarding the unmodified message to the next subclass/default proc.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Tool window styles, subclass, rounded corners. Call once on the UI thread. `wake` is called
/// (on the UI thread, from the window proc) after an event is queued for [`take_events`].
pub fn init_window(hwnd: Hwnd, wake: Box<dyn Fn() + Send + Sync>) -> Result<String, String> {
    let _ = WAKE.set(wake);
    let _ = SHOW_MSG.set(show_message());
    let h = hw(hwnd);
    // SAFETY: `h` is the live eframe window owned by this thread; these calls only change its
    // extended style bits and install a subclass whose proc is a valid `extern "system"` fn.
    let sub_ok = unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let ex = (ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex as i32 as isize);
        let st = popup_style(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        SetWindowLongPtrW(h, GWL_STYLE, st as i32 as isize);
        SetWindowPos(
            h,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
        .map_err(err)?;
        SetWindowSubclass(h, Some(subclass_proc), SUBCLASS_ID, 0).as_bool()
    };
    let pref = DWMWCP_ROUND;
    // SAFETY: `pref` outlives the call and the size passed matches its type.
    let corner = unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of_val(&pref) as u32,
        )
    };
    Ok(format!(
        "init_window: subclass installed={sub_ok}, rounded corners={:?}",
        corner.map_err(err)
    ))
}

fn show_message() -> u32 {
    // SAFETY: the argument is a valid, NUL-terminated static wide string.
    unsafe { RegisterWindowMessageW(w!("SkyDial.ShowWindow")) }
}

/// Claims the single-instance mutex. Returns false when another instance is already running,
/// after asking it to show its widget. Any failure to detect or signal is ignored (returns true
/// when the mutex can't be created, so the app still starts; false only with a live instance).
pub fn claim_single_instance() -> bool {
    // SAFETY: a null security descriptor and a valid static wide name are accepted.
    let created = unsafe { CreateMutexW(None, false, w!("Local\\SkyDial.SingleInstance")) };
    // SAFETY: read of the calling thread's last error right after the call above, nothing between.
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // The handle is deliberately never closed: the mutex lives as long as this process.
    if created.is_err() || !exists {
        return true;
    }
    // The widget window is the winit window titled exactly "SkyDial" (the settings window has a
    // different title, and other classes are not matched).
    // SAFETY: valid static wide strings; the returned handle is only used to post a message.
    unsafe {
        if let Ok(h) = FindWindowW(w!("Window Class"), w!("SkyDial")) {
            let _ = PostMessageW(Some(h), show_message(), WPARAM(0), LPARAM(0));
        }
    }
    false
}

/// Shows a native popup menu at the cursor (not clipped to the window). Blocks until closed;
/// the chosen item is delivered through the MenuEvent handler.
pub fn show_context_menu(hwnd: Hwnd, menu: &tray_icon::menu::Menu) {
    use tray_icon::menu::ContextMenu;
    // SAFETY: hwnd is our own live window and the call runs on the thread that owns it.
    unsafe {
        menu.show_context_menu_for_hwnd(hwnd, None);
    }
}

/// Lets the window take focus (on) for typing, or returns it to its pinned position (off).
pub fn set_interactive(hwnd: Hwnd, on: bool) -> Result<(), String> {
    let h = hw(hwnd);
    INTERACTIVE.store(on, Ordering::SeqCst);
    if !on {
        return set_pin_mode(hwnd, current_mode());
    }
    // SAFETY: SetWindowPos/SetForegroundWindow on our own live window; no pointers involved.
    unsafe {
        SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE).map_err(err)?;
        if !SetForegroundWindow(h).as_bool() {
            crate::log_line("SetForegroundWindow refused");
        }
    }
    Ok(())
}

/// Applies `mode`. While the add panel is open (interactive) the window is not sent to the
/// bottom, so changing mode or re-applying it does not hide the panel.
pub fn set_pin_mode(hwnd: Hwnd, mode: PinMode) -> Result<(), String> {
    let h = hw(hwnd);
    match mode {
        PinMode::Desktop => {
            MODE.store(0, Ordering::SeqCst);
            // SAFETY: SetWindowPos on our own live window; no pointers involved.
            unsafe {
                SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, FLAGS_KEEP).map_err(err)?;
                if !INTERACTIVE.load(Ordering::SeqCst) {
                    SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, FLAGS_KEEP).map_err(err)?;
                }
            }
        }
        PinMode::OnTop => {
            MODE.store(1, Ordering::SeqCst);
            // SAFETY: as above.
            unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, FLAGS_KEEP).map_err(err)? };
        }
    }
    Ok(())
}

/// Outer window rect in physical pixels.
pub fn window_rect(hwnd: Hwnd) -> Option<Rect> {
    let mut rc = RECT::default();
    // SAFETY: `rc` is a valid out-pointer to a local; the handle is our own window.
    unsafe { GetWindowRect(hw(hwnd), &mut rc).ok()? };
    Some(to_rect(rc))
}

/// Moves the window's top-left to `(x, y)` in physical pixels, keeping size and Z order.
pub fn move_window(hwnd: Hwnd, x: i32, y: i32) -> Result<(), String> {
    // SAFETY: SetWindowPos on our own live window; no pointers involved.
    unsafe {
        SetWindowPos(
            hw(hwnd),
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .map_err(err)
    }
}

fn work_area(mon: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<Rect> {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `mi` is a valid MONITORINFO with cbSize set; `mon` came from MonitorFrom*.
    unsafe {
        GetMonitorInfoW(mon, &mut mi)
            .as_bool()
            .then(|| to_rect(mi.rcWork))
    }
}

/// Work area (physical pixels) of the monitor nearest to `r`.
pub fn work_area_nearest(r: Rect) -> Option<Rect> {
    let rc = RECT {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    };
    // SAFETY: `rc` is a valid RECT that outlives the call.
    work_area(unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST) })
}

/// Work area (physical pixels) of the primary monitor.
pub fn primary_work_area() -> Option<Rect> {
    // SAFETY: plain query with a by-value point.
    work_area(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) })
}

pub fn window_dpi(hwnd: Hwnd) -> u32 {
    // SAFETY: read-only query on our own window.
    unsafe { GetDpiForWindow(hw(hwnd)) }
}

/// Diagnostic (`--diag`): Windows version, e.g. `10.0.19045`.
pub fn os_version() -> String {
    let mut vi = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `vi` is a valid OSVERSIONINFOW with its size field set, outliving the call.
    let st = unsafe { RtlGetVersion(&mut vi) };
    format!(
        "{}.{}.{} (status {:#x})",
        vi.dwMajorVersion, vi.dwMinorVersion, vi.dwBuildNumber, st.0
    )
}

fn fmt_rect(r: &RECT) -> String {
    format!(
        "({},{},{},{}) {}x{}",
        r.left,
        r.top,
        r.right,
        r.bottom,
        r.right - r.left,
        r.bottom - r.top
    )
}

/// Diagnostic (`--diag`): styles, window/client/extended-frame rects and DPI of the window.
pub fn diag_window(hwnd: Hwnd) -> String {
    let h = hw(hwnd);
    // SAFETY: read-only style queries on our own window.
    let (style, ex) = unsafe {
        (
            GetWindowLongPtrW(h, GWL_STYLE) as u32,
            GetWindowLongPtrW(h, GWL_EXSTYLE) as u32,
        )
    };
    let (mut wr, mut cr, mut fb) = (RECT::default(), RECT::default(), RECT::default());
    // SAFETY: each out-pointer is a valid local RECT; the handle is our own window.
    let (w_ok, c_ok) = unsafe {
        (
            GetWindowRect(h, &mut wr).is_ok(),
            GetClientRect(h, &mut cr).is_ok(),
        )
    };
    // SAFETY: `fb` is a valid RECT and the size passed matches its type.
    let dwm = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut fb as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    let bad = |ok: bool| if ok { "" } else { "(failed)" };
    format!(
        "style={style:#010x} exstyle={ex:#010x} window_rect={}{} client_rect={}{} dwm_frame={}{} dpi={}",
        fmt_rect(&wr),
        bad(w_ok),
        fmt_rect(&cr),
        bad(c_ok),
        fmt_rect(&fb),
        bad(dwm.is_ok()),
        window_dpi(hwnd)
    )
}

/// Diagnostic (`--diag`): GL vendor/renderer/version and the current GL viewport.
pub fn gl_info(gl: &eframe::glow::Context) -> String {
    use eframe::glow::{HasContext, RENDERER, VENDOR, VERSION, VIEWPORT};
    let mut vp = [0i32; 4];
    // SAFETY: glGetString/glGetIntegerv are valid with a current context, which eframe's
    // creation/update callbacks guarantee; `vp` has room for the 4 viewport ints.
    let (vendor, renderer, version) = unsafe {
        gl.get_parameter_i32_slice(VIEWPORT, &mut vp);
        (
            gl.get_parameter_string(VENDOR),
            gl.get_parameter_string(RENDERER),
            gl.get_parameter_string(VERSION),
        )
    };
    format!("gl vendor={vendor:?} renderer={renderer:?} version={version:?} viewport={vp:?}")
}

const RUN_KEY: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_NAME: windows::core::PCWSTR = w!("SkyDial");

/// Current user's Run-key value `SkyDial`, if present.
pub fn run_value_get() -> Option<String> {
    let mut bytes = 0u32;
    // SAFETY: valid static wide strings; no data pointer, so only the size is returned.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut bytes),
        )
    };
    if r.0 != 0 || bytes == 0 {
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: `buf` is valid for `size` bytes, and both outlive the call.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if r.0 != 0 {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn open_run_key() -> Result<HKEY, String> {
    let mut key = HKEY::default();
    // SAFETY: valid static wide string and a valid out-pointer to a local.
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_SET_VALUE, &mut key) }
        .ok()
        .map_err(err)?;
    Ok(key)
}

/// Writes the Run-key value `SkyDial` for the current user (no admin rights needed).
pub fn run_value_set(value: &str) -> Result<(), String> {
    let key = open_run_key()?;
    let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: reinterprets a valid u16 slice as bytes of twice the length (u8 has no alignment).
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
    // SAFETY: `key` was just opened with KEY_SET_VALUE; the name is a static wide string and
    // `bytes` is valid for the call.
    let r = unsafe { RegSetValueExW(key, RUN_NAME, None, REG_SZ, Some(bytes)) };
    // SAFETY: closing the handle opened above, exactly once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    r.ok().map_err(err)
}

/// Removes the Run-key value `SkyDial`. A value that is already absent counts as success.
pub fn run_value_delete() -> Result<(), String> {
    let key = open_run_key()?;
    // SAFETY: `key` was just opened with KEY_SET_VALUE; the name is a static wide string.
    let r = unsafe { RegDeleteValueW(key, RUN_NAME) };
    // SAFETY: closing the handle opened above, exactly once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    r.ok().map_err(err)
}
