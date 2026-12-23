//! Tessera's own windows, its tray icon, and the queue of things that happened.
//!
//! Windows can call a window procedure in the middle of almost any other call.
//! So the procedures here only add to a queue, and the main loop does the work.

use crate::editor::Mouse;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::Path;
use tessera_core::geom::Rect;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

pub const MAIN_CLASS: PCWSTR = w!("TesseraMain");
const OVERLAY_CLASS: PCWSTR = w!("TesseraOverlay");
const EDITOR_CLASS: PCWSTR = w!("TesseraEditor");
const WM_TRAY: u32 = WM_APP + 1;
/// Sent by a second `tessera.exe` with a command on its command line.
pub const WM_COMMAND_LINE: u32 = WM_APP + 2;
/// Command of test builds: plug pretend screens in or out while running.
#[cfg(debug_assertions)]
const PRETEND: usize = 99;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    DragStart(isize),
    DragEnd(isize),
    Timer(usize),
    Hotkey(usize),
    ScreensChanged,
    Tray,
    Edit,
    Screens,
    Layout(usize),
    Reload,
    Quit,
    Mouse(Mouse, i32, i32),
    Key(u16),
    Char(char),
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn push(event: Event) {
    QUEUE.with_borrow_mut(|q| {
        // Several of these in a row mean the same as one.
        if q.back() == Some(&event) && matches!(event, Event::Timer(_) | Event::ScreensChanged) {
            return;
        }
        q.push_back(event);
    });
    // Some calls come while GetMessage waits; this makes it return.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0)) };
}

pub fn next_event() -> Option<Event> {
    QUEUE.with_borrow_mut(|q| q.pop_front())
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => push(Event::Timer(wp.0)),
        WM_HOTKEY => push(Event::Hotkey(wp.0)),
        WM_DISPLAYCHANGE | WM_DPICHANGED => push(Event::ScreensChanged),
        // Zoom and taskbar changes come as different settings, so look at any of them.
        WM_SETTINGCHANGE => push(Event::ScreensChanged),
        WM_TRAY if matches!(lp.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP) => push(Event::Tray),
        WM_COMMAND_LINE => match wp.0 {
            1 => push(Event::Edit),
            2 => push(Event::Layout(lp.0 as usize)),
            3 => push(Event::Reload),
            4 => push(Event::Quit),
            5 => push(Event::Screens),
            #[cfg(debug_assertions)]
            PRETEND => {
                crate::screen::pretend::COUNT.store(lp.0 as usize, std::sync::atomic::Ordering::Relaxed);
                push(Event::ScreensChanged);
            }
            _ => {}
        },
        WM_CLOSE => push(Event::Quit),
        m if m != 0 && m == TASKBAR_CREATED.get() => add_tray_icon(hwnd),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

unsafe extern "system" fn editor_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mouse = |kind| push(Event::Mouse(kind, lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32));
    match msg {
        WM_MOUSEMOVE => mouse(Mouse::Move),
        WM_LBUTTONDOWN => mouse(Mouse::Down),
        WM_LBUTTONUP => mouse(Mouse::Up),
        WM_RBUTTONUP => mouse(Mouse::Right),
        // Bit 30: the key was down already. Holding Shift must not repaint endlessly.
        WM_KEYDOWN if [VK_SHIFT.0, VK_CONTROL.0].contains(&(wp.0 as u16)) && lp.0 & (1 << 30) != 0 => {}
        WM_KEYDOWN => push(Event::Key(wp.0 as u16)),
        // Letting go of Shift turns the cutting line again.
        WM_KEYUP if wp.0 as u16 == VK_SHIFT.0 => push(Event::Key(VK_SHIFT.0)),
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32) {
                push(Event::Char(c));
            }
        }
        WM_CLOSE => push(Event::Key(0x1B)),
        // The editor sets the pointer itself.
        WM_SETCURSOR => return LRESULT(1),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

unsafe extern "system" fn on_drag(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 {
        let h = hwnd.0 as isize;
        push(if event == EVENT_SYSTEM_MOVESIZESTART { Event::DragStart(h) } else { Event::DragEnd(h) });
    }
}

fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None) }.map(Into::into).unwrap_or_default()
}

/// Makes the hidden main window and the zone overlay, and starts listening for drags.
pub fn start() -> Result<(HWND, HWND)> {
    unsafe {
        for (name, proc) in [
            (MAIN_CLASS, main_proc as unsafe extern "system" fn(_, _, _, _) -> _),
            (OVERLAY_CLASS, overlay_proc),
            (EDITOR_CLASS, editor_proc),
        ] {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance(),
                lpszClassName: name,
                ..Default::default()
            });
        }
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        // An ordinary hidden window: message-only ones are not told about screen changes.
        let main = CreateWindowExW(
            WS_EX_TOOLWINDOW, MAIN_CLASS, w!("Tessera"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance()), None,
        )?;
        let overlay = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            OVERLAY_CLASS, w!("Tessera zones"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance()), None,
        )?;
        let hook = SetWinEventHook(
            EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, None, Some(on_drag), 0, 0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        if hook.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        add_tray_icon(main);
        Ok((main, overlay))
    }
}

pub fn editor_window(area: Rect) -> Result<HWND> {
    unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            EDITOR_CLASS, w!("Tessera layout editor"), WS_POPUP,
            area.l, area.t, area.w(), area.h(), None, None, Some(instance()), None,
        )
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}

fn copy_text(to: &mut [u16], s: &str) {
    let room = to.len() - 1;
    for (slot, c) in to[..room].iter_mut().zip(s.encode_utf16()) {
        *slot = c;
    }
}

/// Three tiles: the "Main and stack" layout.
fn icon() -> HICON {
    const N: i32 = 32;
    let tiles = [
        (Rect::new(2, 3, 18, 29), [0xFFu8, 0x6B, 0x2F, 0xFF]),
        (Rect::new(20, 3, 30, 15), [0xE8, 0xB0, 0x8A, 0xFF]),
        (Rect::new(20, 17, 30, 29), [0xB8, 0x58, 0x38, 0xFF]),
    ];
    let mut color = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            color.extend(tiles.iter().find(|t| t.0.contains(x, y)).map_or([0; 4], |t| t.1));
        }
    }
    let mask = [0u8; (N * N / 8) as usize];
    unsafe { CreateIcon(Some(instance()), N, N, 1, 32, mask.as_ptr(), color.as_ptr()) }.unwrap_or_default()
}

fn add_tray_icon(hwnd: HWND) {
    thread_local!(static ICON: HICON = icon());
    let mut d = tray_data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = ICON.with(|i| *i);
    copy_text(&mut d.szTip, "Tessera");
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &d) };
}

pub fn remove_tray_icon(hwnd: HWND) {
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd)) };
}

pub fn notify(hwnd: HWND, title: &str, text: &str) {
    let mut d = tray_data(hwnd);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_INFO;
    copy_text(&mut d.szInfoTitle, title);
    copy_text(&mut d.szInfo, text);
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

/// Shows a menu at the mouse and waits. Items: number, text, ticked; an empty
/// text is a line. Returns 0 if nothing was picked.
pub fn popup_menu(hwnd: HWND, items: &[(usize, String, bool)]) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        for (id, text, ticked) in items {
            let flags = match (text.is_empty(), ticked) {
                (true, _) => MF_SEPARATOR,
                (_, true) => MF_STRING | MF_CHECKED,
                _ => MF_STRING,
            };
            // A single & would underline the next letter instead of showing.
            let _ = AppendMenuW(menu, flags, *id, &HSTRING::from(text.replace('&', "&&")));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu stays open when you click elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        picked.0 as usize
    }
}

pub fn open_folder(path: &Path) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(path), None, None, SW_SHOWNORMAL) };
}
