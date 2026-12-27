use super::*;
use pricelens::{Frame, Offer};
use std::cell::RefCell;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;

// One settings window per UI thread. Keep the image out of persistent settings.
thread_local! {
    static IMAGE: RefCell<Option<Frame>> = const { RefCell::new(None) };
}

pub(super) fn forget() {
    IMAGE.set(None);
}

pub(super) fn reset(window: HWND) {
    if diagnostics_selected(window) {
        monitor::reset(window, true);
        clear_request(window, "Ожидание наведения в Steam");
    } else {
        stop(window);
    }
}

pub(super) fn stop(window: HWND) {
    monitor::reset(window, false);
    clear_request(window, "");
}

pub fn clear_request(window: HWND, status: &str) {
    forget();
    take_capture();
    set_text(window, DETAILS, "");
    set_text(window, TIMINGS, "");
    layout::set_diagnostic_text(window, BOUNDS, status);
    unsafe {
        InvalidateRect(GetDlgItem(window, FRAGMENT), null(), 0);
    }
}

pub fn begin_request(window: HWND, frame: &Frame, region: &Frame, (x, y): (i32, i32)) {
    layout::set_diagnostic_text(window, TIMINGS, "");
    let bounds = |crop: &Frame| {
        let left = x - crop.pointer.0 as i32;
        let top = y - crop.pointer.1 as i32;
        let right = left + crop.width as i32 - 1;
        let bottom = top + crop.height() as i32 - 1;
        format!("({left}, {top}) — ({right}, {bottom})")
    };
    IMAGE.set(Some(Frame {
        pixels: region.pixels.clone(),
        width: region.width,
        pointer: region.pointer,
    }));
    layout::set_diagnostic_text(
        window,
        BOUNDS,
        &format!(
            "Захват {}   ·   Указатель ({x}, {y})\r\nОбласть цены {}   ·   Координаты экрана в пикселях",
            bounds(frame),
            bounds(region)
        ),
    );
    layout::set_diagnostic_text(window, DETAILS, "Распознавание…");
    unsafe {
        InvalidateRect(GetDlgItem(window, FRAGMENT), null(), 0);
    }
}

pub fn finish_request(window: HWND, text: &str, offer: Option<&Offer>) {
    if !IMAGE.with_borrow(Option::is_some) {
        return;
    }
    let result = match offer {
        Some(Offer::Single(reading) | Offer::Recovered { reading, .. }) => reading.to_string(),
        Some(Offer::Discount { before, after, .. }) => {
            format!("До скидки  {before}\r\nСо скидкой  {after}")
        }
        None => "Сумма и валюта не определены".into(),
    };
    let text = if text.is_empty() {
        "нет текста"
    } else {
        text
    };
    layout::set_diagnostic_text(window, DETAILS, &format!("{result}\r\nТекст OCR  {text}"));
}

pub(super) fn draw(item: &DRAWITEMSTRUCT) {
    unsafe {
        let dc = item.hDC;
        let area = item.rcItem;
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, 0x261b12);
        FillRect(dc, &area, brush);
        IMAGE.with_borrow(|image| {
            let Some(frame) = image else { return };
            let margin = area.bottom / 12;
            if frame.width as i32 >= area.right - 2 * margin
                || frame.height() as i32 >= area.bottom - 2 * margin
            {
                // Keep the entire boundary visible above a 2× detail around the pointer.
                let split = area.bottom / 3;
                draw_frame(dc, frame, area.right, 0, split);
                let width = frame
                    .width
                    .min(((area.right - 2 * margin) / 2).max(1) as usize);
                let height = frame
                    .height()
                    .min(((area.bottom - split - 2 * margin) / 2).max(1) as usize);
                let (x, y) = frame.pointer;
                let left = x.saturating_sub(width / 2).min(frame.width - width);
                let top = y.saturating_sub(height / 2).min(frame.height() - height);
                let detail = Frame {
                    pixels: frame
                        .pixels
                        .chunks_exact(frame.width)
                        .skip(top)
                        .take(height)
                        .flat_map(|row| row[left..left + width].iter().copied())
                        .collect(),
                    width,
                    pointer: (x - left, y - top),
                };
                draw_frame(dc, &detail, area.right, split, area.bottom - split);
            } else {
                draw_frame(dc, frame, area.right, 0, area.bottom);
            }
        });
    }
}

fn draw_frame(dc: HDC, frame: &Frame, available: i32, offset: i32, rows: i32) {
    unsafe {
        let brush = GetStockObject(DC_BRUSH);
        let w = frame.width as i32;
        let h = frame.height() as i32;
        let margin = rows / 12;
        let scale =
            ((available - 2 * margin) as f64 / w as f64).min((rows - 2 * margin) as f64 / h as f64);
        let width = (w as f64 * scale).round() as i32;
        let height = (h as f64 * scale).round() as i32;
        let left = (available - width) / 2;
        let top = offset + (rows - height) / 2;
        let pixels: Vec<u32> = frame
            .pixels
            .iter()
            .map(|&v| u32::from(v) * 0x10101)
            .collect();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..std::mem::zeroed()
            },
            ..std::mem::zeroed()
        };
        SetStretchBltMode(dc, COLORONCOLOR);
        StretchDIBits(
            dc,
            left,
            top,
            width,
            height,
            0,
            0,
            w,
            h,
            pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        SetDCBrushColor(dc, 0xffd966);
        let right = left + width;
        let bottom = top + height;
        FrameRect(
            dc,
            &RECT {
                left: left - 1,
                top: top - 1,
                right: right + 1,
                bottom: bottom + 1,
            },
            brush,
        );
        let x = left + (2 * frame.pointer.0 as i32 + 1) * width / (2 * w);
        let y = top + (2 * frame.pointer.1 as i32 + 1) * height / (2 * h);
        SetDCBrushColor(dc, 0x55caff);
        for (l, t, r, b) in [
            (x - 1, top - margin, x + 2, top),
            (x - 1, bottom, x + 2, bottom + margin),
            (left - margin, y - 1, left, y + 2),
            (right, y - 1, right + margin, y + 2),
        ] {
            FillRect(
                dc,
                &RECT {
                    left: l,
                    top: t,
                    right: r,
                    bottom: b,
                },
                brush,
            );
        }
    }
}
