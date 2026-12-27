use std::ptr::null_mut;
use windows_sys::{Win32::Graphics::Gdi::*, core::w};

pub fn render(text: &str, size: i32) -> Option<(Vec<u8>, usize)> {
    let text: Vec<_> = text.encode_utf16().collect();
    let width = (text.len() + 2) * size as usize;
    let height = 2 * size as usize;
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as _,
            biWidth: width as _,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..std::mem::zeroed()
        };
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            ANTIALIASED_QUALITY as _,
            0,
            w!("Segoe UI"),
        );
        if bitmap.is_null() || font.is_null() {
            DeleteObject(bitmap);
            DeleteObject(font);
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bitmap);
        let prev = SelectObject(dc, font);
        PatBlt(dc, 0, 0, width as _, height as _, BLACKNESS);
        SetBkColor(dc, 0);
        SetTextColor(dc, 0xffffff);
        let ok = TextOutW(dc, 6, size / 4, text.as_ptr(), text.len() as _);
        GdiFlush();
        let pixels = std::slice::from_raw_parts(bits.cast::<u32>(), width * height)
            .iter()
            .map(|&v| v as u8)
            .collect();
        SelectObject(dc, prev);
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteObject(bitmap);
        DeleteDC(dc);

        (ok != 0).then_some((pixels, width))
    }
}
