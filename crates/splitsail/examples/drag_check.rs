//! Checks a running Splitsail for real: opens a window, drags it with the mouse and
//! presses the shortcuts, and looks where the window ends up.
//!
//! It moves the mouse for a few seconds. Start Splitsail with fresh settings first:
//!   splitsail --settings <empty folder>
//!   cargo run -p splitsail --example drag_check
//!
//! Several screens on one, in a debug build:
//!   splitsail --settings <folder> --pretend-screens 4
//!   cargo run -p splitsail --example drag_check -- <folder> 4

use std::sync::atomic::{AtomicI32, Ordering};
use splitsail_core::{config::Layouts, geom::Rect};
use std::{process::exit, thread::sleep, time::Duration};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// Like programs that refuse to get narrower than this.
static MIN_WIDTH: AtomicI32 = AtomicI32::new(0);

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let done = DefWindowProcW(h, m, w, l);
        if m == WM_GETMINMAXINFO {
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize.x = MIN_WIDTH.load(Ordering::Relaxed).max(140);
        }
        done
    }
}

fn send(input: INPUT) {
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    sleep(Duration::from_millis(30));
}

fn button(flags: MOUSE_EVENT_FLAGS) {
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } });
}

fn key(vk: VIRTUAL_KEY, up: bool) {
    let extended = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN].contains(&vk);
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } } });
}

fn chord(keys: &[VIRTUAL_KEY]) {
    keys.iter().for_each(|k| key(*k, false));
    keys.iter().rev().for_each(|k| key(*k, true));
    sleep(Duration::from_millis(400));
}

/// Drags the title bar to a point, holding the given keys.
fn drag(h: HWND, to: (i32, i32), keys: &[VIRTUAL_KEY], escape: bool) {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).unwrap();
        let from = (r.left + 120, r.top + 15);
        SetCursorPos(from.0, from.1).unwrap();
        // Only ever press the button on our own window.
        assert_eq!(GetAncestor(WindowFromPoint(POINT { x: from.0, y: from.1 }), GA_ROOT), h, "test window is covered");
        button(MOUSEEVENTF_LEFTDOWN);
        for i in 1..=12 {
            SetCursorPos(from.0 + (to.0 - from.0) * i / 12, from.1 + (to.1 - from.1) * i / 12).unwrap();
            sleep(Duration::from_millis(20));
            if i == 4 {
                keys.iter().for_each(|k| key(*k, false));
            }
        }
        sleep(Duration::from_millis(500));
        if escape {
            key(VK_ESCAPE, false);
            sleep(Duration::from_millis(150));
            key(VK_ESCAPE, true);
        }
        button(MOUSEEVENTF_LEFTUP);
        keys.iter().for_each(|k| key(*k, true));
        sleep(Duration::from_millis(500));
    }
}

fn seen(h: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, 16).unwrap() };
    [r.left, r.top, r.right, r.bottom]
}

/// Drops the window on every zone of every pretend screen.
fn check_screens(h: HWND, folder: &str, count: usize, work: Rect, check: &mut dyn FnMut(&str, bool, String)) {
    let layouts = Layouts::load(&std::path::Path::new(folder).join("layouts.toml")).unwrap();
    let (w, half) = (work.w() / 2, work.h() / 2);
    let part = |l, t, r, b| Rect::new(l * w, t * half, r * w, b * half).offset(work.l, work.t);
    let screens = match count {
        2 => vec![part(0, 0, 1, 2), part(1, 0, 2, 2)],
        3 => vec![part(0, 0, 1, 1), part(0, 1, 1, 2), part(1, 0, 2, 2)],
        _ => vec![part(0, 0, 1, 1), part(1, 0, 2, 1), part(0, 1, 1, 2), part(1, 1, 2, 2)],
    };
    let seen_rect = || { let s = seen(h); Rect::new(s[0], s[1], s[2], s[3]) };
    for (i, area) in screens.iter().enumerate() {
        let layout = &layouts.list[layouts.index_for(&format!("pretend-{}", i + 1))];
        let gap = (8.0 * [1.0, 1.5, 1.25, 2.0][i] as f32).round() as i32;
        let zones = layout.tree.zones(*area, gap);
        let mut wrong = Vec::new();
        for z in &zones {
            // In a narrow zone the title bar is all buttons, with nothing left to grab.
            unsafe { SetWindowPos(h, None, 500, 300, 640, 400, SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
            drag(h, z.center(), &[VK_SHIFT], false);
            if !z.grow(1).encloses(&seen_rect()) || !seen_rect().grow(1).encloses(z) {
                wrong.push((*z, seen_rect()));
            }
        }
        check(&format!("screen {}: {} \u{2192} {} zones filled", i + 1, layout.name, zones.len()), wrong.is_empty(), format!("{wrong:?}"));
        MIN_WIDTH.store(500, Ordering::Relaxed);
        unsafe { SetWindowPos(h, None, 500, 300, 640, 400, SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
        drag(h, zones[zones.len() - 1].center(), &[VK_SHIFT], false);
        let r = seen_rect();
        check(&format!("screen {}: a window that is too wide stays on it", i + 1), r.w() > 450 && area.encloses(&r), format!("{r:?} in {area:?}"));
        MIN_WIDTH.store(0, Ordering::Relaxed);
    }
    let first = &layouts.list[layouts.index_for("pretend-1")];
    unsafe { SetWindowPos(h, None, 500, 300, 640, 400, SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
    drag(h, first.tree.zones(screens[0], 8)[0].center(), &[VK_SHIFT], false);
    let mut steps = 0;
    while screens[0].encloses(&seen_rect()) && steps < 12 {
        chord(&[VK_CONTROL, VK_MENU, VK_RIGHT]);
        steps += 1;
    }
    let r = seen_rect();
    check("Ctrl+Alt+Right walks on to the next screen", screens[1..].iter().any(|s| s.encloses(&r)), format!("{r:?}"));

    let last = &layouts.list[layouts.index_for(&format!("pretend-{count}"))];
    let gap = (8.0 * [1.0, 1.5, 1.25, 2.0][count - 1] as f32).round() as i32;
    let zone = last.tree.zones(screens[count - 1], gap)[0];
    let reset = || unsafe { SetWindowPos(h, None, 500, 300, 640, 400, SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
    let plug = |n: isize| unsafe {
        let main = FindWindowW(w!("SplitsailMain"), None).unwrap();
        PostMessageW(Some(main), WM_APP + 2, WPARAM(99), LPARAM(n)).unwrap();
        sleep(Duration::from_millis(1200));
    };
    if count > 2 {
        reset();
        drag(h, zone.center(), &[VK_SHIFT], false);
        plug(2);
        reset(); // Windows moves windows off a screen that is gone.
        plug(count as isize);
        check("a window returns to its zone when its screen is back", zone.grow(1).encloses(&seen_rect()) && seen_rect().w() + 2 >= zone.w(), format!("{:?} want {zone:?}", seen_rect()));
    }
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).unwrap();
        if FindWindowW(w!("SplitsailMain"), None).is_err() {
            println!("Splitsail is not running");
            exit(2);
        }
        // The window needs its own message loop while this thread drives the mouse.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let inst = GetModuleHandleW(None).unwrap().into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: inst,
                lpszClassName: w!("SplitsailCheck"),
                hbrBackground: HBRUSH(6 as _),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                ..Default::default()
            };
            RegisterClassW(&class);
            let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
            let h = CreateWindowExW(WS_EX_TOPMOST, w!("SplitsailCheck"), w!("Splitsail check"), style, 500, 300, 640, 400, None, None, Some(inst), None).unwrap();
            let _ = SetForegroundWindow(h);
            tx.send(h.0 as isize).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
        });
        let h = HWND(rx.recv().unwrap() as _);
        sleep(Duration::from_millis(600));
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let screen = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(screen, &mut info).unwrap();
        let (mut dpi, mut y) = (96, 96);
        GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dpi, &mut y).unwrap();
        let g = (8.0 * dpi as f32 / 96.0).round() as i32;
        let a = info.rcWork;
        let half = (a.right - a.left - g * 3) as f64 / 2.0;
        let left = [a.left + g, a.top + g, a.left + g + half.round() as i32, a.bottom - g];
        let right = [left[2] + g, a.top + g, a.right - g, a.bottom - g];
        let both = [left[0], left[1], right[2], right[3]];
        let mid = (a.top + a.bottom) / 2;
        let quarter = (a.right - a.left) / 4;

        let mut failed = 0;
        let mut check = |name: &str, ok: bool, detail: String| {
            println!("{} {name}{}", if ok { "ok  " } else { "FAIL" }, if ok { String::new() } else { format!(": {detail}") });
            failed += !ok as i32;
        };
        let near = |r: [i32; 4], want: [i32; 4]| r.iter().zip(want).all(|(a, b)| (a - b).abs() <= 1);
        let size = |r: [i32; 4]| (r[2] - r[0], r[3] - r[1]);
        let original = size(seen(h));
        println!("work area {}x{}, scaling {}%", a.right - a.left, a.bottom - a.top, dpi * 100 / 96);

        let args: Vec<String> = std::env::args().collect();
        if let [_, folder, count] = &args[..] {
            check_screens(h, folder, count.parse().unwrap(), Rect::new(a.left, a.top, a.right, a.bottom), &mut check);
            exit(failed.min(1));
        }

        drag(h, (a.left + quarter, mid), &[], false);
        check("plain drag leaves the size alone", size(seen(h)) == original, format!("{:?}", seen(h)));
        drag(h, (a.right - quarter, mid), &[VK_SHIFT], false);
        check("Shift+drag fills the right zone", near(seen(h), right), format!("{:?} want {right:?}", seen(h)));
        drag(h, (a.left + quarter, mid), &[VK_SHIFT], true);
        check("Escape cancels", near(seen(h), right), format!("{:?} want {right:?}", seen(h)));
        drag(h, ((left[2] + right[0]) / 2, mid), &[VK_SHIFT], false);
        check("dropping on the line fills both zones", near(seen(h), both), format!("{:?} want {both:?}", seen(h)));
        drag(h, (a.left + quarter, mid), &[], false);
        check("dragging out gives the old size back", size(seen(h)) == original, format!("{:?} want {original:?}", size(seen(h))));

        if GetForegroundWindow() != h {
            println!("another window took the keyboard; shortcuts not checked");
            exit(1);
        }
        chord(&[VK_CONTROL, VK_MENU, VK_RIGHT]);
        check("Ctrl+Alt+Right", near(seen(h), right), format!("{:?} want {right:?}", seen(h)));
        chord(&[VK_CONTROL, VK_MENU, VK_LEFT]);
        check("Ctrl+Alt+Left", near(seen(h), left), format!("{:?} want {left:?}", seen(h)));
        chord(&[VK_CONTROL, VK_MENU, VK_SHIFT, VK_RIGHT]);
        check("Ctrl+Alt+Shift+Right stretches", near(seen(h), both), format!("{:?} want {both:?}", seen(h)));
        let _ = ShowWindow(h, SW_MAXIMIZE);
        sleep(Duration::from_millis(500));
        chord(&[VK_CONTROL, VK_MENU, VK_LEFT]);
        check("works on a maximized window", near(seen(h), left), format!("{:?} want {left:?}", seen(h)));
        chord(&[VK_LWIN, VK_CONTROL, VK_T]);
        check("Win+Ctrl+T takes it off the top", GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0, "still on top".into());
        exit(failed.min(1));
    }
}
