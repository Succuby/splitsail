#![windows_subsystem = "windows"]

mod app;
mod editor;
mod gfx;
mod panel;
mod screen;
mod shell;
mod win;

use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

const USAGE: &str = "splitsail                  start, in the tray\n\
splitsail edit             open the layout editor\n\
splitsail screens          manage all screens\n\
splitsail layout <number>  switch layout on the screen under the mouse\n\
splitsail reload           read the settings again\n\
splitsail quit             close Splitsail\n\n\
--settings <folder>      keep the settings somewhere else";

fn say(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Splitsail"), MB_OK | MB_ICONINFORMATION) };
}

struct Args {
    /// Number for `WM_COMMAND_LINE`, and its value.
    command: Option<(usize, isize)>,
    settings: Option<PathBuf>,
}

fn args() -> Option<Args> {
    let mut out = Args { command: None, settings: None };
    let mut list = std::env::args_os().skip(1);
    while let Some(a) = list.next() {
        match a.to_str()? {
            "edit" => out.command = Some((1, 0)),
            "layout" => {
                let n: isize = list.next()?.to_str()?.parse().ok()?;
                out.command = Some((2, (1..=999).contains(&n).then_some(n - 1)?));
            }
            "screens" => out.command = Some((5, 0)),
            "reload" => out.command = Some((3, 0)),
            "quit" => out.command = Some((4, 0)),
            "--settings" => out.settings = Some(list.next()?.into()),
            #[cfg(debug_assertions)]
            "--pretend-screens" => {
                let n = list.next()?.to_str()?.parse().ok()?;
                screen::pretend::COUNT.store(n, std::sync::atomic::Ordering::Relaxed);
            }
            _ => return None,
        }
    }
    Some(out)
}

fn main() {
    let Some(args) = args() else { return say(USAGE) };
    // Kept until the program ends; it marks that Splitsail is running.
    let _mutex = unsafe { CreateMutexW(None, false, w!("Local\\Splitsail.Running")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if let Some((command, value)) = args.command {
            unsafe {
                if let Ok(running) = FindWindowW(shell::MAIN_CLASS, None) {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    let _ = PostMessageW(Some(running), shell::WM_COMMAND_LINE, WPARAM(command), LPARAM(value));
                }
            }
        }
        return;
    }
    if args.command.is_some_and(|c| c.0 == 4) {
        return;
    }
    let dir = args.settings.or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Splitsail")));
    let Some(dir) = dir else { return say("Windows did not say where settings belong (APPDATA is not set).") };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return say(&format!("The settings folder could not be made:\n{}\n{e}", dir.display()));
    }
    if let Err(e) = run(dir, args.command) {
        say(&format!("Splitsail could not start.\n{e}"));
    }
}

fn run(dir: PathBuf, command: Option<(usize, isize)>) -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (main, overlay) = shell::start()?;
        let mut app = app::App::new(main, overlay, dir)?;
        if let Some((command, value)) = command {
            let _ = PostMessageW(Some(main), shell::WM_COMMAND_LINE, WPARAM(command), LPARAM(value));
        }
        let mut msg = MSG::default();
        'running: while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            while let Some(event) = shell::next_event() {
                if !app.handle(event) {
                    break 'running;
                }
            }
        }
        app.close();
        shell::remove_tray_icon(main);
        Ok(())
    }
}
