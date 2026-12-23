//! Measures the connected screens.

use splitsail_core::geom::Rect;
use splitsail_core::screens::Shape;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::{BOOL, PCWSTR};

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub handle: isize,
    /// Stays the same when screens are unplugged and plugged in again.
    pub id: String,
    pub name: String,
    pub full: Rect,
    /// The screen without the taskbar.
    pub work: Rect,
    /// Zoom: 1.0 at 100%.
    pub scale: f32,
    pub hertz: u32,
}

impl Monitor {
    pub fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    pub fn shape(&self) -> Shape {
        Shape { work: self.work, scale: self.scale }
    }

    pub fn size_text(&self) -> String {
        format!("{} × {} at {:.0}%", self.full.w(), self.full.h(), self.scale * 100.0)
    }
}

pub fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// Screen ids with the names people know them by, such as "DELL U2720Q".
fn names() -> Vec<(String, String)> {
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).is_err() {
            return Vec::new();
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None).is_err() {
            return Vec::new();
        }
        path.truncate(paths as usize);
        path.iter()
            .filter_map(|p| {
                let mut d = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                d.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
                d.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
                d.header.adapterId = p.targetInfo.adapterId;
                d.header.id = p.targetInfo.id;
                if DisplayConfigGetDeviceInfo(&mut d.header) != 0 {
                    return None;
                }
                let built_in = [
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
                ]
                .contains(&d.outputTechnology);
                let name = if built_in { "Built-in screen".into() } else { text(&d.monitorFriendlyDeviceName) };
                Some((text(&d.monitorDevicePath), name))
            })
            .collect()
    }
}

/// Every connected screen, from left to right.
pub fn measure() -> Vec<Monitor> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    let names = names();
    let mut all: Vec<Monitor> = unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut handles as *mut _ as isize));
        handles
            .into_iter()
            .filter_map(|m| {
                let mut info = MONITORINFOEXW::default();
                info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
                GetMonitorInfoW(m, &mut info as *mut _ as *mut MONITORINFO).ok().ok()?;
                let gdi = PCWSTR(info.szDevice.as_ptr());
                let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
                // 1 = EDD_GET_DEVICE_INTERFACE_NAME: ask for the id of the physical screen.
                let found = EnumDisplayDevicesW(gdi, 0, &mut device, 1).as_bool();
                let id = text(if found { &device.DeviceID } else { &info.szDevice });
                let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                let _ = EnumDisplaySettingsW(gdi, ENUM_CURRENT_SETTINGS, &mut mode);
                let (mut dx, mut dy) = (96, 96);
                let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                let name = names.iter().find(|n| n.0.eq_ignore_ascii_case(&id)).map(|n| n.1.clone());
                Some(Monitor {
                    handle: m.0 as isize,
                    name: name.filter(|n| !n.is_empty()).unwrap_or_else(|| "Screen".into()),
                    id,
                    full: rect(info.monitorInfo.rcMonitor),
                    work: rect(info.monitorInfo.rcWork),
                    scale: dx as f32 / 96.0,
                    hertz: mode.dmDisplayFrequency,
                })
            })
            .collect()
    };
    #[cfg(debug_assertions)]
    pretend::split(&mut all);
    all.sort_by_key(|m| (m.full.l, m.full.t));
    all
}

/// Test builds can treat one real screen as several, each with another zoom:
/// `splitsail --pretend-screens 4`.
#[cfg(debug_assertions)]
pub mod pretend {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub static COUNT: AtomicUsize = AtomicUsize::new(0);

    pub fn split(all: &mut Vec<Monitor>) {
        let parts: &[(i32, i32, i32, i32)] = match COUNT.load(Ordering::Relaxed) {
            2 => &[(0, 0, 1, 2), (1, 0, 2, 2)],
            3 => &[(0, 0, 1, 1), (0, 1, 1, 2), (1, 0, 2, 2)],
            4 => &[(0, 0, 1, 1), (1, 0, 2, 1), (0, 1, 1, 2), (1, 1, 2, 2)],
            _ => return,
        };
        let Some(real) = all.first().cloned() else { return };
        let (w, h) = (real.work.w() / 2, real.work.h() / 2);
        *all = parts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let area = Rect::new(p.0 * w, p.1 * h, p.2 * w, p.3 * h).offset(real.work.l, real.work.t);
                Monitor {
                    handle: i as isize + 1,
                    id: format!("pretend-{}", i + 1),
                    name: format!("Pretend {}", i + 1),
                    full: area,
                    work: area,
                    scale: [1.0, 1.5, 1.25, 2.0][i],
                    hertz: 60,
                }
            })
            .collect();
    }
}
