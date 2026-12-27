use crate::{
    settings::{Position, Tooltip},
    tooltip::Role,
};
use std::ptr::{null, null_mut};
use windows::{
    Win32::{
        Foundation::RECT as DrawRect,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC as DrawDC,
        },
    },
    core::{Error, Result, w},
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, PartialEq)]
pub struct ScreenPointer {
    pub x: i32,
    pub y: i32,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    dpi: u32,
}

impl ScreenPointer {
    pub fn position(self) -> (i32, i32) {
        (self.x, self.y)
    }

    pub fn at(pointer: POINT) -> Option<Self> {
        unsafe {
            let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let (mut dpi, mut dpi_y) = (0, 0);
            if GetMonitorInfoW(monitor, &mut info) == 0
                || GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) < 0
                || dpi == 0
            {
                return None;
            }
            let work = info.rcWork;
            Some(Self {
                x: pointer.x,
                y: pointer.y,
                left: work.left,
                top: work.top,
                right: work.right,
                bottom: work.bottom,
                dpi,
            })
        }
    }

    fn place(
        self,
        mut size: SIZE,
        clearance: i32,
        preferred: Position,
    ) -> Option<(POINT, SIZE, f32)> {
        let width = self.right - self.left;
        let height = self.bottom - self.top;
        let gap = clearance.max(self.pixels(24));
        let below = self.bottom - self.y - gap;
        let above = self.y - gap - self.top;
        let available = below.max(above).min(height);
        if available <= 0 || width <= 0 {
            return None;
        }

        // Keep the entire layout, including wrapped notices, clear of the watched pixels.
        let fit = (available as f32 / size.cy as f32)
            .min(width as f32 / size.cx as f32)
            .min(1.);
        size.cx = ((size.cx as f32 * fit).ceil() as i32).min(width);
        size.cy = ((size.cy as f32 * fit).ceil() as i32).min(available);
        let y = if size.cy <= below && (!preferred.above() || size.cy > above) {
            self.y + gap
        } else {
            self.y - gap - size.cy
        };
        let offset = self.pixels(14);
        let left = self.x - offset - size.cx;
        let right = self.x + offset;
        let x = match preferred {
            Position::Below | Position::Above => self.x - size.cx / 2,
            Position::BelowLeft | Position::AboveLeft => {
                if left < self.left && right + size.cx <= self.right {
                    right
                } else {
                    left
                }
            }
            Position::BelowRight | Position::AboveRight => {
                if right + size.cx > self.right && left >= self.left {
                    left
                } else {
                    right
                }
            }
        };
        let position = POINT {
            x: x.clamp(self.left, self.right - size.cx),
            y: y.clamp(self.top, self.bottom - size.cy),
        };
        Some((position, size, self.dpi as f32 * fit))
    }

    pub fn pixels(self, dips: i32) -> i32 {
        (dips * self.dpi as i32 + 48) / 96
    }
}

pub struct Overlay {
    window: HWND,
    renderer: Renderer,
}

struct Renderer {
    graphics: ID2D1Factory,
    text: IDWriteFactory,
}

impl Renderer {
    fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                graphics: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                text: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            })
        }
    }
}

impl Overlay {
    pub fn new() -> Result<Self> {
        unsafe {
            let renderer = Renderer::new()?;
            let window = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                w!("STATIC").as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            if window.is_null() {
                return Err(Error::from_win32());
            }
            Ok(Self { window, renderer })
        }
    }

    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.window, SW_HIDE);
        }
    }

    /// Discard the reading if the target changed or the tooltip could not fit.
    pub fn show(
        &self,
        pointer: ScreenPointer,
        clearance: i32,
        text: &[(Role, String)],
        style: Tooltip,
        still_current: impl FnOnce() -> bool,
    ) -> Result<bool> {
        unsafe {
            let Some((position, size, surface)) =
                self.renderer.render(pointer, clearance, text, style)?
            else {
                self.hide();
                return Ok(false);
            };
            // First-time font setup can take longer than a hover polling interval.
            if !still_current() {
                self.hide();
                return Ok(false);
            }
            let blend = blend();
            if UpdateLayeredWindow(
                self.window,
                null_mut(),
                &position,
                &size,
                surface.dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            ) == 0
            {
                return Err(Error::from_win32());
            }
            ShowWindow(self.window, SW_SHOWNOACTIVATE);
            Ok(true)
        }
    }
}

struct Palette {
    background: D2D1_COLOR_F,
    source: D2D1_COLOR_F,
    equivalent: D2D1_COLOR_F,
    notice: D2D1_COLOR_F,
}

impl Palette {
    fn new(style: Tooltip) -> Self {
        let opacity = 1. - f32::from(style.transparency) / 100.;
        if style.light {
            Self {
                background: color(245, 249, 253, opacity),
                source: color(0, 66, 116, 1.),
                equivalent: color(15, 28, 42, 1.),
                notice: color(94, 47, 0, 1.),
            }
        } else {
            Self {
                background: color(18, 30, 45, opacity),
                source: color(124, 206, 255, 1.),
                equivalent: color(239, 245, 251, 1.),
                notice: color(255, 207, 125, 1.),
            }
        }
    }
}

fn blend() -> BLENDFUNCTION {
    BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    }
}

pub fn preview(
    dc: HDC,
    width: i32,
    height: i32,
    display_dpi: u32,
    style: Tooltip,
    text: &[(Role, String)],
) -> Result<()> {
    // Let DirectWrite wrap long prices before the renderer fits the full block.
    let dpi = display_dpi;
    let mut pointer = ScreenPointer {
        x: 0,
        y: 0,
        left: 0,
        top: 0,
        right: width,
        bottom: height,
        dpi,
    };
    pointer.x = match style.position {
        Position::Above | Position::Below => width / 2,
        Position::AboveLeft | Position::BelowLeft => width - pointer.pixels(32),
        Position::AboveRight | Position::BelowRight => pointer.pixels(22),
    };
    pointer.y = if style.position.above() {
        height - pointer.pixels(30)
    } else {
        pointer.pixels(8)
    };
    if let Some((pos, size, surface)) = Renderer::new()?.render(pointer, 0, text, style)? {
        unsafe {
            let arrow = LoadCursorW(null_mut(), IDC_ARROW);
            let side = pointer.pixels(28);
            DrawIconEx(
                dc,
                pointer.x,
                pointer.y,
                arrow,
                side,
                side,
                0,
                null_mut(),
                DI_NORMAL,
            );
            if AlphaBlend(
                dc,
                pos.x,
                pos.y,
                size.cx,
                size.cy,
                surface.dc,
                0,
                0,
                size.cx,
                size.cy,
                blend(),
            ) == 0
            {
                return Err(Error::from_win32());
            }
        }
    }
    Ok(())
}

impl Renderer {
    fn render(
        &self,
        pointer: ScreenPointer,
        clearance: i32,
        text: &[(Role, String)],
        style: Tooltip,
    ) -> Result<Option<(POINT, SIZE, Surface)>> {
        let scale = pointer.dpi as f32 / 96.0;
        let max_width = ((pointer.right - pointer.left) as f32 / scale - 32.).clamp(100., 420.);
        let palette = Palette::new(style);
        let (size, lines) = self.layout(text, max_width, scale, f32::from(style.font), &palette)?;
        let Some((position, size, dpi)) = pointer.place(size, clearance, style.position) else {
            return Ok(None);
        };
        let surface = Surface::new(size)?;
        self.draw(surface.dc, size, dpi, &lines, palette.background)?;
        Ok(Some((position, size, surface)))
    }

    fn layout(
        &self,
        text: &[(Role, String)],
        max_width: f32,
        scale: f32,
        font: f32,
        palette: &Palette,
    ) -> Result<(SIZE, Vec<Line>)> {
        let mut lines = Vec::new();
        let mut width = 0f32;
        let mut y = 10.;
        for (role, line) in text {
            let (size, weight, color) = match role {
                Role::Source => (font + 2., DWRITE_FONT_WEIGHT_SEMI_BOLD, palette.source),
                Role::Equivalent => (font, DWRITE_FONT_WEIGHT_NORMAL, palette.equivalent),
                Role::Notice => (font - 2., DWRITE_FONT_WEIGHT_NORMAL, palette.notice),
            };
            unsafe {
                let font = self.text.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("ru-RU"),
                )?;
                let utf16: Vec<_> = line.encode_utf16().collect();
                let layout = self
                    .text
                    .CreateTextLayout(&utf16, &font, max_width, 1000.)?;
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                width = width.max(metrics.width);
                lines.push(Line { layout, color, y });
                y += metrics.height + 4.;
            }
        }
        let size = SIZE {
            cx: ((width + 28.) * scale).ceil() as i32,
            cy: ((y + 6.) * scale).ceil() as i32,
        };
        Ok((size, lines))
    }

    fn draw(
        &self,
        dc: HDC,
        size: SIZE,
        dpi: f32,
        lines: &[Line],
        background: D2D1_COLOR_F,
    ) -> Result<()> {
        unsafe {
            let target = self
                .graphics
                .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    // This small bitmap is copied back to a layered window on every show.
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    ..Default::default()
                })?;
            target.BindDC(
                DrawDC(dc),
                &DrawRect {
                    left: 0,
                    top: 0,
                    right: size.cx,
                    bottom: size.cy,
                },
            )?;
            let brush = target.CreateSolidColorBrush(&background, None)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.BeginDraw();
            target.Clear(None);
            let bounds = target.GetSize();
            target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.,
                        top: 0.,
                        right: bounds.width,
                        bottom: bounds.height,
                    },
                    radiusX: 10.,
                    radiusY: 10.,
                },
                &brush,
            );
            for line in lines {
                brush.SetColor(&line.color);
                target.DrawTextLayout(
                    D2D_POINT_2F { x: 14., y: line.y },
                    &line.layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            target.EndDraw(None, None)
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.window);
        }
    }
}

struct Line {
    layout: IDWriteTextLayout,
    color: D2D1_COLOR_F,
    y: f32,
}

fn color(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a,
    }
}

// A top-down BGRA bitmap shared by Direct2D and UpdateLayeredWindow.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
}

impl Surface {
    fn new(size: SIZE) -> Result<Self> {
        unsafe {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                ..std::mem::zeroed()
            };
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(Error::from_win32());
            }
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            let surface = Self { dc, bitmap };
            if bitmap.is_null() || SelectObject(dc, bitmap).is_null() {
                return Err(Error::from_win32());
            }
            Ok(surface)
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_discount_preview_keeps_display_scale_at_double_dpi() {
        let size = SIZE { cx: 544, cy: 960 };
        for currency in [
            pricelens::Currency::KZT,
            pricelens::Currency::RUB,
            pricelens::Currency::USD,
        ] {
            let style = Tooltip {
                font: 19,
                precision: 4,
                ..Tooltip::default()
            };
            let lines = crate::tooltip::preview(style, currency, true);
            let surface = Surface::new(size).unwrap();
            unsafe {
                PatBlt(surface.dc, 0, 0, size.cx, size.cy, BLACKNESS);
                preview(surface.dc, size.cx, size.cy, 192, style, &lines).unwrap();
                // Ten rows of 19 DIP text plus padding, measured through the rendered background.
                let height = (0..size.cy)
                    .filter(|&y| GetPixel(surface.dc, size.cx / 2, y) != 0)
                    .count();
                assert!(
                    height >= 520 && height < size.cy as usize,
                    "{currency:?}: {height}px"
                );
                // Source headings are blue, equivalents are white. Ignore gaps
                // within a wrapped heading and the pointer above the example.
                let mut bands = Vec::new();
                for y in (64..size.cy).step_by(4) {
                    for x in (0..size.cx).step_by(5) {
                        let pixel = GetPixel(surface.dc, x, y);
                        let red = pixel & 255;
                        let blue = (pixel >> 16) & 255;
                        if blue > 210 {
                            let source = red < 160;
                            if bands.last() != Some(&source) {
                                bands.push(source);
                            }
                            break;
                        }
                    }
                }
                assert_eq!(
                    bands,
                    [true, false, true, false, true, false],
                    "{currency:?}"
                );
            }
        }
    }

    #[test]
    fn tooltip_follows_the_selected_direction_and_flips_only_at_blocked_edges() {
        use Position::*;
        let overlay = Overlay::new().unwrap();
        let lines = [(Role::Source, "$10.00".into())];
        for (position, x, y, horizontal, vertical) in [
            (Above, 400, 300, 0, -1),
            (Below, 400, 300, 0, 1),
            (AboveLeft, 400, 300, -1, -1),
            (AboveRight, 400, 300, 1, -1),
            (BelowLeft, 400, 300, -1, 1),
            (BelowRight, 400, 300, 1, 1),
            (AboveLeft, 0, 300, 1, -1),
            (BelowRight, 799, 300, -1, 1),
            (AboveRight, 400, 0, 1, 1),
            (BelowLeft, 400, 599, -1, -1),
            (AboveLeft, 0, 0, 1, 1),
        ] {
            let pointer = ScreenPointer {
                x,
                y,
                left: 0,
                top: 0,
                right: 800,
                bottom: 600,
                dpi: 96,
            };
            let style = Tooltip {
                position,
                ..Default::default()
            };
            assert!(overlay.show(pointer, 24, &lines, style, || true).unwrap());
            unsafe {
                let mut rect = std::mem::zeroed();
                assert_ne!(GetWindowRect(overlay.window, &mut rect), 0);
                assert!(
                    match horizontal {
                        -1 => rect.right < x,
                        1 => rect.left > x,
                        _ => (rect.left + rect.right - 2 * x).abs() <= 1,
                    },
                    "{position:?} at {x},{y}"
                );
                assert!(
                    if vertical < 0 {
                        rect.bottom <= y - 24
                    } else {
                        rect.top >= y + 24
                    },
                    "{position:?} at {x},{y}"
                );
            }
        }
    }

    #[test]
    fn full_tooltip_stays_on_the_left_monitor_at_every_edge_and_corner() {
        let overlay = Overlay::new().unwrap();
        let lines = [
            (Role::Source, "2 680 KZT".into()),
            (Role::Equivalent, "RUB  536,00 ₽".into()),
            (Role::Equivalent, "USD  $5.36".into()),
            (
                Role::Notice,
                "Проверьте сумму. Одна из цифр плохо видна.".into(),
            ),
        ];
        for dpi in [96, 120, 144, 168, 192] {
            for x in [-640, -340, -41] {
                for y in [-120, 100, 319] {
                    let pointer = ScreenPointer {
                        x,
                        y,
                        left: -640,
                        top: -120,
                        right: -40,
                        bottom: 320,
                        dpi,
                    };
                    assert!(
                        overlay
                            .show(pointer, 24, &lines, Tooltip::default(), || true)
                            .unwrap()
                    );
                    unsafe {
                        let mut rect = std::mem::zeroed();
                        assert_ne!(GetWindowRect(overlay.window, &mut rect), 0);
                        assert!(rect.left >= -640 && rect.right <= -40);
                        assert!(rect.top >= -120 && rect.bottom <= 320);
                        assert!(rect.bottom <= y - 24 || rect.top >= y + 24);
                    }
                }
            }
        }
    }

    #[test]
    fn tooltip_renders_above_a_price_at_the_bottom_edge_without_taking_input() {
        unsafe {
            let overlay = Overlay::new().unwrap();
            let width = GetSystemMetrics(SM_CXSCREEN);
            let height = GetSystemMetrics(SM_CYSCREEN);
            let pointer = POINT {
                x: width - 2,
                y: height - 2,
            };
            let screen_pointer = ScreenPointer::at(pointer).unwrap();
            let lines = crate::tooltip::lines(
                &pricelens::Reading {
                    amount: pricelens::Amount {
                        minor: 1000,
                        currency: pricelens::Currency::USD,
                    },
                    warning: None,
                },
                &crate::rates::Status::control(),
                2,
            );
            overlay
                .show(screen_pointer, 24, &lines, Tooltip::default(), || true)
                .unwrap();
            let mut bounds = std::mem::zeroed();
            assert_ne!(GetWindowRect(overlay.window, &mut bounds), 0);
            assert!(bounds.right <= width && bounds.left >= 0);
            assert!(bounds.bottom <= pointer.y - 24 && bounds.top >= 0);
            assert!(bounds.bottom - bounds.top > 60);
            assert_ne!(IsWindowVisible(overlay.window), 0);
            assert_ne!(GetForegroundWindow(), overlay.window);
            assert_ne!(
                WindowFromPoint(POINT {
                    x: bounds.left + 30,
                    y: bounds.top + 30
                }),
                overlay.window
            );
            assert!(
                !overlay
                    .show(screen_pointer, 24, &lines, Tooltip::default(), || false)
                    .unwrap()
            );
            assert_eq!(IsWindowVisible(overlay.window), 0);
        }
    }
}
