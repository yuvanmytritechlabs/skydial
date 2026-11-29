//! The only module containing `unsafe`. Thin safe wrappers over Win32 for the M0 spike.
//! A window handle is passed around as a plain `isize` (`Hwnd`) so callers stay Win32-free.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetParent,
    GetWindowLongPtrW, GetWindowRect, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST,
    SMTO_NORMAL, STYLESTRUCT, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW, SetForegroundWindow, SetParent,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOWPOS, WM_MOUSEACTIVATE, WM_NCDESTROY,
    WM_STYLECHANGING, WM_WINDOWPOSCHANGING, WS_CHILD, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_POPUP,
    WS_VISIBLE,
};
use windows::core::{BOOL, w};

pub type Hwnd = isize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinMode {
    DesktopBottom,
    DesktopWorkerW,
    OnTop,
}

impl PinMode {
    fn to_u8(self) -> u8 {
        self as u8
    }
    fn from_u8(v: u8) -> PinMode {
        match v {
            1 => PinMode::DesktopWorkerW,
            2 => PinMode::OnTop,
            _ => PinMode::DesktopBottom,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(0);
/// While set (add panel open) the DesktopBottom hooks let the window activate and rise.
static INTERACTIVE: AtomicBool = AtomicBool::new(false);
/// Window style saved while parented to the WorkerW layer.
static SAVED_STYLE: AtomicIsize = AtomicIsize::new(0);
const SUBCLASS_ID: usize = 0x534b_5944;
const WM_SPAWN_WORKERW: u32 = 0x052C;

pub fn current_mode() -> PinMode {
    PinMode::from_u8(MODE.load(Ordering::SeqCst))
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

/// Subclass proc: while in `DesktopBottom` keeps the window at the bottom of the Z order and
/// refuses click activation (which would raise it).
unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_STYLECHANGING {
        let ss = lparam.0 as *mut STYLESTRUCT;
        if !ss.is_null() {
            // SAFETY: for WM_STYLECHANGING lParam points to a valid STYLESTRUCT that the system
            // lets us modify for the duration of this message.
            unsafe {
                if wparam.0 as i32 == GWL_EXSTYLE.0 {
                    (*ss).styleNew = ((*ss).styleNew | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
                } else if wparam.0 as i32 == GWL_STYLE.0
                    && current_mode() == PinMode::DesktopWorkerW
                {
                    (*ss).styleNew = ((*ss).styleNew | WS_CHILD.0) & !WS_POPUP.0;
                }
            }
        }
    } else if msg == WM_NCDESTROY {
        // SAFETY: removing our own subclass from the window being destroyed.
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
        }
    }
    if current_mode() == PinMode::DesktopBottom && !INTERACTIVE.load(Ordering::SeqCst) {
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

/// Tool window styles, subclass, rounded corners. Call once on the UI thread.
pub fn init_window(hwnd: Hwnd) -> Result<String, String> {
    let h = hw(hwnd);
    // SAFETY: `h` is the live eframe window owned by this thread; these calls only change its
    // extended style bits and install a subclass whose proc is a valid `extern "system"` fn.
    let sub_ok = unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let ex = (ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex as i32 as isize);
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

pub fn show_window(hwnd: Hwnd, visible: bool) -> Result<(), String> {
    // SAFETY: ShowWindow on our own live window handle.
    unsafe {
        let _ = ShowWindow(hw(hwnd), if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
    if visible {
        set_pin_mode(hwnd, current_mode())?;
    }
    Ok(())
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

pub fn set_pin_mode(hwnd: Hwnd, mode: PinMode) -> Result<(), String> {
    let h = hw(hwnd);
    let prev = current_mode();
    if prev == PinMode::DesktopWorkerW && mode != PinMode::DesktopWorkerW {
        detach_worker_w(h)?;
    }
    match mode {
        PinMode::DesktopBottom => {
            MODE.store(mode.to_u8(), Ordering::SeqCst);
            // SAFETY: SetWindowPos on our own live window; no pointers involved.
            unsafe {
                SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, FLAGS_KEEP).map_err(err)?;
                SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, FLAGS_KEEP).map_err(err)?;
            }
        }
        PinMode::OnTop => {
            MODE.store(mode.to_u8(), Ordering::SeqCst);
            // SAFETY: as above.
            unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, FLAGS_KEEP).map_err(err)? };
        }
        PinMode::DesktopWorkerW => {
            if prev != PinMode::DesktopWorkerW {
                // On failure attach_worker_w rolls back, so MODE (still `prev`) matches reality.
                attach_worker_w(h)?;
                MODE.store(mode.to_u8(), Ordering::SeqCst);
            }
        }
    }
    Ok(())
}

fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 64];
    // SAFETY: `buf` is a valid writable slice for the duration of the call.
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe extern "system" fn enum_find_defview(h: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: plain FindWindowExW query on a handle supplied by EnumWindows.
    let has = unsafe { FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None) }.is_ok();
    if has {
        // SAFETY: lparam is the `*mut isize` passed by `find_wallpaper_parent`, alive during the enumeration.
        unsafe { *(lparam.0 as *mut isize) = h.0 as isize };
        return BOOL(0);
    }
    BOOL(1)
}

fn find_wallpaper_parent() -> Result<HWND, String> {
    // SAFETY: only window lookups/messages to the shell's Progman window, with out-pointers to
    // locals that outlive each call.
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).map_err(err)?;
        let mut res = 0usize;
        SendMessageTimeoutW(
            progman,
            WM_SPAWN_WORKERW,
            WPARAM(0xD),
            LPARAM(1),
            SMTO_NORMAL,
            1000,
            Some(&mut res),
        );
        let mut owner: isize = 0;
        let _ = EnumWindows(
            Some(enum_find_defview),
            LPARAM(&mut owner as *mut isize as isize),
        );
        if owner == 0 {
            return Err("SHELLDLL_DefView not found".into());
        }
        let owner = HWND(owner as *mut c_void);
        let cls = class_name(owner);
        crate::log_line(&format!(
            "WorkerW: DefView owner class={cls} hwnd={:?} progman={:?}",
            owner.0, progman.0
        ));
        if cls == "WorkerW" {
            // Pre-24H2 layout: wallpaper layer is the next top-level WorkerW after the DefView owner.
            let t = FindWindowExW(None, Some(owner), w!("WorkerW"), None).map_err(err)?;
            crate::log_line(&format!("WorkerW: layout A (sibling), target={:?}", t.0));
            Ok(t)
        } else {
            // 24H2 layout: DefView lives in Progman, wallpaper layer is a WorkerW child of Progman.
            let t = FindWindowExW(Some(progman), None, w!("WorkerW"), None).map_err(err)?;
            crate::log_line(&format!("WorkerW: layout B (child), target={:?}", t.0));
            Ok(t)
        }
    }
}

/// `saved` style with WS_VISIBLE taken from the window's current style.
fn style_keep_visible(h: HWND, saved: isize) -> isize {
    // SAFETY: read-only style query on our own window.
    let cur = unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32;
    ((saved as u32 & !WS_VISIBLE.0) | (cur & WS_VISIBLE.0)) as i32 as isize
}

/// Puts the window back under the desktop with `style` at `(x, y)`.
fn restore_toplevel(h: HWND, style: isize, x: i32, y: i32) -> Result<(), String> {
    // SAFETY: SetParent(None) re-parents to the desktop; style is restored afterwards as
    // documented for child -> popup reparenting. No pointers involved.
    unsafe {
        let r = SetParent(h, None).map_err(err);
        SetWindowLongPtrW(h, GWL_STYLE, style_keep_visible(h, style));
        let p = SetWindowPos(
            h,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
        .map_err(err);
        r.and(p)
    }
}

fn attach_worker_w(h: HWND) -> Result<(), String> {
    let target = find_wallpaper_parent()?;
    let mut rc = RECT::default();
    // SAFETY: `rc` is a valid out-pointer; handles are live windows. Style is switched to
    // WS_CHILD before SetParent as documented for popup -> child reparenting.
    let style = unsafe {
        GetWindowRect(h, &mut rc).map_err(err)?;
        GetWindowLongPtrW(h, GWL_STYLE)
    };
    SAVED_STYLE.store(style, Ordering::SeqCst);
    // SAFETY: as above; MapWindowPoints writes into a local array.
    let res = unsafe {
        let s = (style as u32 & !WS_POPUP.0) | WS_CHILD.0;
        SetWindowLongPtrW(h, GWL_STYLE, s as i32 as isize);
        SetParent(h, Some(target)).map_err(err).and_then(|_| {
            let mut pt = [POINT {
                x: rc.left,
                y: rc.top,
            }];
            MapWindowPoints(None, Some(target), &mut pt);
            SetWindowPos(
                h,
                None,
                pt[0].x,
                pt[0].y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )
            .map_err(err)
        })
    };
    if let Err(e) = res {
        if let Err(r) = restore_toplevel(h, style, rc.left, rc.top) {
            crate::log_line(&format!("attach rollback incomplete: {r}"));
        }
        return Err(e);
    }
    Ok(())
}

fn detach_worker_w(h: HWND) -> Result<(), String> {
    let mut rc = RECT::default();
    // SAFETY: `rc` is a valid out-pointer to a local.
    unsafe { GetWindowRect(h, &mut rc).map_err(err)? };
    // Leave WorkerW mode first so the style hook does not force WS_CHILD back on.
    MODE.store(PinMode::DesktopBottom.to_u8(), Ordering::SeqCst);
    restore_toplevel(h, SAVED_STYLE.load(Ordering::SeqCst), rc.left, rc.top)
}

pub fn diagnostics(hwnd: Hwnd) -> String {
    let h = hw(hwnd);
    let mut rc = RECT::default();
    // SAFETY: read-only queries on our own window; `rc` is a valid out-pointer.
    unsafe {
        let _ = GetWindowRect(h, &mut rc);
        format!(
            "hwnd={:?} style=0x{:08X} exstyle=0x{:08X} parent={:?} dpi={} rect=({},{})-({},{}) mode={:?}",
            h.0,
            GetWindowLongPtrW(h, GWL_STYLE) as u32,
            GetWindowLongPtrW(h, GWL_EXSTYLE) as u32,
            GetParent(h).map(|p| p.0).unwrap_or(std::ptr::null_mut()),
            GetDpiForWindow(h),
            rc.left,
            rc.top,
            rc.right,
            rc.bottom,
            current_mode()
        )
    }
}
