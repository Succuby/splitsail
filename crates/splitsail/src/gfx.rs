//! Draws with Direct2D into a see-through window.

use splitsail_core::geom::Rect;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{Result, w};

pub type Color = [f32; 4];

pub fn alpha(c: [f32; 3], a: f32) -> Color {
    [c[0], c[1], c[2], a]
}

pub const NAVY: [f32; 3] = [0.027, 0.047, 0.105];
pub const LINE: [f32; 3] = [0.30, 0.42, 0.70];
pub const WHITE: [f32; 3] = [0.93, 0.95, 1.0];

pub struct Canvas {
    target: ID2D1DCRenderTarget,
    write: IDWriteFactory,
    dc: HDC,
    bitmap: HBITMAP,
    size: (i32, i32),
}

impl Canvas {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                // Software: nothing to lose when the graphics driver restarts.
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self { target, write, dc: CreateCompatibleDC(None), bitmap: HBITMAP::default(), size: (0, 0) })
        }
    }

    /// Repaints a layered window so it covers `area` on the screen.
    pub fn paint(&mut self, hwnd: HWND, area: Rect, draw: impl FnOnce(&Painter)) -> Result<()> {
        let (w, h) = (area.w(), area.h());
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        unsafe {
            if self.size != (w, h) {
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h,
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let new = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
                SelectObject(self.dc, new.into());
                let _ = DeleteObject(self.bitmap.into());
                self.bitmap = new;
                self.size = (w, h);
            }
            self.target.BindDC(self.dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            self.target.BeginDraw();
            self.target.Clear(Some(&D2D1_COLOR_F::default()));
            draw(&Painter { target: &self.target, write: &self.write });
            self.target.EndDraw(None, None)?;
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x: area.l, y: area.t }),
                Some(&SIZE { cx: w, cy: h }),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}

pub struct Painter<'a> {
    target: &'a ID2D1DCRenderTarget,
    write: &'a IDWriteFactory,
}

fn rounded(r: Rect, radius: f32, inset: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rect_f(r, inset), radiusX: radius, radiusY: radius }
}

fn rect_f(r: Rect, inset: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.l as f32 + inset,
        top: r.t as f32 + inset,
        right: r.r as f32 - inset,
        bottom: r.b as f32 - inset,
    }
}

impl Painter<'_> {
    fn brush(&self, c: Color) -> Option<ID2D1SolidColorBrush> {
        let color = D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] };
        unsafe { self.target.CreateSolidColorBrush(&color, None).ok() }
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        if let Some(b) = self.brush(c) {
            unsafe { self.target.FillRoundedRectangle(&rounded(r, radius, 0.0), &b) }
        }
    }

    pub fn stroke(&self, r: Rect, radius: f32, width: f32, c: Color) {
        if let Some(b) = self.brush(c) {
            unsafe { self.target.DrawRoundedRectangle(&rounded(r, radius, width / 2.0), &b, width, None) }
        }
    }

    /// One line of text in the middle of `r`.
    pub fn text(&self, s: &str, r: Rect, size: f32, c: Color) {
        let Some(brush) = self.brush(c) else { return };
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let Ok(format) = self.write.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            ) else {
                return;
            };
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            self.target.DrawText(
                &s,
                &format,
                &rect_f(r, 0.0),
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}
