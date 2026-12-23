//! Questions about, and changes to, other programs' windows and the screens.

use tessera_core::geom::Rect;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, PWSTR};

#[derive(Clone, Debug)]
pub struct Monitor {
    pub handle: isize,
    /// Stays the same when screens are unplugged and plugged in again.
    pub id: String,
    /// The screen without the taskbar.
    pub work: Rect,
    /// 1.0 at 100% scaling.
    pub scale: f32,
}

impl Monitor {
    pub fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut handles as *mut _ as isize));
        handles
            .into_iter()
            .filter_map(|m| {
                let mut info = MONITORINFOEXW::default();
                info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
                GetMonitorInfoW(m, &mut info as *mut _ as *mut MONITORINFO).ok().ok()?;
                let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
                // 1 = EDD_GET_DEVICE_INTERFACE_NAME: ask for the id of the physical screen.
                let found = EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut device, 1).as_bool();
                let id = text(if found { &device.DeviceID } else { &info.szDevice });
                let (mut dx, mut dy) = (96, 96);
                let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                Some(Monitor {
                    handle: m.0 as isize,
                    id,
                    work: rect(info.monitorInfo.rcWork),
                    scale: dx as f32 / 96.0,
                })
            })
            .collect()
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn monitor_at((x, y): (i32, i32)) -> isize {
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST).0 as isize }
}

pub fn monitor_of(hwnd: HWND) -> isize {
    unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0 as isize }
}

pub fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

pub fn alive(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

fn window_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    rect(r)
}

/// What you see of the window. Windows 10 and 11 add an invisible border
/// around it, which is part of `window_rect`.
pub fn visible_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32)
    };
    if ok.is_ok() { rect(r) } else { window_rect(hwnd) }
}

/// The size the window has, or returns to when it is maximized now.
pub fn normal_size(hwnd: HWND) -> (i32, i32) {
    if unsafe { IsZoomed(hwnd).as_bool() } {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if unsafe { GetWindowPlacement(hwnd, &mut p) }.is_ok() {
            let r = rect(p.rcNormalPosition);
            return (r.w(), r.h());
        }
    }
    let r = window_rect(hwnd);
    (r.w(), r.h())
}

fn program_name(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        if ok.is_err() {
            return String::new();
        }
        text(&buf).rsplit('\\').next().unwrap_or_default().to_lowercase()
    }
}

/// True for ordinary program windows; false for menus, dialogs, the taskbar and so on.
pub fn manageable(hwnd: HWND, exclude: &[String]) -> bool {
    unsafe {
        if hwnd.is_invalid() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        if GetAncestor(hwnd, GA_ROOT) != hwnd {
            return false;
        }
        let style = WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_TOOLWINDOW) {
            return false;
        }
        // Popups are mostly menus; the ones that resize and have buttons are real windows.
        let buttons = style.contains(WS_CAPTION) || style.contains(WS_MINIMIZEBOX) || style.contains(WS_MAXIMIZEBOX);
        if style.contains(WS_POPUP) && !(style.contains(WS_THICKFRAME) && buttons) {
            return false;
        }
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
            let r = window_rect(owner);
            if IsWindowVisible(owner).as_bool() && r.w() != 0 && r.h() != 0 {
                return false;
            }
        }
        // Cloaked: on another virtual desktop, or a suspended Store app.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        let mut class = [0u16; 64];
        GetClassNameW(hwnd, &mut class);
        if cloaked != 0 || ["Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Progman", "WorkerW"].contains(&text(&class).as_str()) {
            return false;
        }
    }
    exclude.is_empty() || {
        let name = program_name(hwnd);
        !exclude.iter().any(|e| e.eq_ignore_ascii_case(&name))
    }
}

/// While a drag starts, a resize pointer means the window is being resized, not moved.
pub fn resizing() -> bool {
    unsafe {
        let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        GetCursorInfo(&mut info).is_ok()
            && [IDC_SIZENS, IDC_SIZEWE, IDC_SIZENESW, IDC_SIZENWSE]
                .iter()
                .any(|&c| LoadCursorW(None, c).is_ok_and(|c| c == info.hCursor))
    }
}

/// Moves a window so its visible part fills `to`. False if Windows refused,
/// which happens for programs running as administrator.
pub fn place(hwnd: HWND, to: Rect) -> bool {
    unsafe {
        if IsHungAppWindow(hwnd).as_bool() {
            return true;
        }
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fixed = !WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32).contains(WS_THICKFRAME);
        // Twice: a window changes its size and border on a screen with other scaling.
        for _ in 0..2 {
            let (outer, seen) = (window_rect(hwnd), visible_rect(hwnd));
            let border = |v: i32| if (0..=40).contains(&v) { v } else { 0 };
            let mut r = Rect::new(
                to.l - border(seen.l - outer.l),
                to.t - border(seen.t - outer.t),
                to.r + border(outer.r - seen.r),
                to.b + border(outer.b - seen.b),
            );
            if fixed {
                r.l = to.l + ((to.w() - outer.w()) / 2).max(0);
                r.t = to.t + ((to.h() - outer.h()) / 2).max(0);
                r.r = r.l + outer.w();
                r.b = r.t + outer.h();
            }
            if SetWindowPos(hwnd, None, r.l, r.t, r.w(), r.h(), SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER).is_err() {
                return false;
            }
        }
        true
    }
}

/// Gives a window its old size back, keeping its title bar under the mouse.
pub fn resize_under_mouse(hwnd: HWND, (w, h): (i32, i32)) {
    let now = window_rect(hwnd);
    let (x, _) = cursor();
    let at = if now.w() > 0 { ((x - now.l) as f32 / now.w() as f32).clamp(0.0, 1.0) } else { 0.5 };
    let left = x - (w as f32 * at) as i32;
    let _ = unsafe { SetWindowPos(hwnd, None, left, now.t, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
}

pub fn is_topmost(hwnd: HWND) -> bool {
    WINDOW_EX_STYLE(unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32).contains(WS_EX_TOPMOST)
}

pub fn set_topmost(hwnd: HWND, on: bool) -> bool {
    let place = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe { SetWindowPos(hwnd, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).is_ok() }
}
