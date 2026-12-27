use super::*;
use windows_sys::Win32::{
    Foundation::POINT,
    UI::Controls::{DRAWITEMSTRUCT, ODS_COMBOBOXEDIT, ODS_SELECTED},
};

fn fill(dc: HDC, r: RECT, color: u32) {
    unsafe {
        SetDCBrushColor(dc, color);
        FillRect(dc, &r, GetStockObject(DC_BRUSH));
    }
}

fn rounded(dc: HDC, r: RECT, radius: i32, bg: u32, line: u32) {
    unsafe {
        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(DC_PEN));
        SetDCBrushColor(dc, bg);
        SetDCPenColor(dc, line);
        RoundRect(dc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
        SelectObject(dc, pen);
        SelectObject(dc, brush);
    }
}

fn surface(dc: HDC, mut r: RECT, radius: i32, bg: u32, line: u32, thickness: i32) {
    rounded(dc, r, radius, bg, line);
    for _ in 1..thickness {
        unsafe {
            InflateRect(&mut r, -1, -1);
        }
        rounded(dc, r, radius, bg, line);
    }
}

fn gradient(dc: HDC, r: RECT, p: Palette) {
    unsafe {
        let vertex = |x, y, color: u32| TRIVERTEX {
            x,
            y,
            Red: (color << 8) as u16,
            Green: (color & 0xff00) as u16,
            Blue: ((color >> 8) & 0xff00) as u16,
            Alpha: 0,
        };
        let vertices = [
            vertex(r.left, 0, p.hover),
            vertex(r.right, 0, mix(p.hover, p.bg, 140)),
            vertex(r.left, r.bottom, mix(p.hover, p.bg, 117)),
            vertex(r.right, r.bottom, p.bg),
        ];
        let mesh = [
            GRADIENT_TRIANGLE {
                Vertex1: 0,
                Vertex2: 1,
                Vertex3: 2,
            },
            GRADIENT_TRIANGLE {
                Vertex1: 1,
                Vertex2: 2,
                Vertex3: 3,
            },
        ];
        GdiGradientFill(
            dc,
            vertices.as_ptr(),
            4,
            mesh.as_ptr().cast(),
            2,
            GRADIENT_FILL_TRIANGLE,
        );
    }
}

pub(in crate::window) fn frame(window: HWND) {
    use windows_sys::Win32::UI::Controls::{
        BPBF_COMPATIBLEBITMAP, BeginBufferedPaint, EndBufferedPaint,
    };
    unsafe {
        // BeginPaint consumes the update region. Keep its exact shape so we
        // don't validate unrelated child changes inside its bounding box.
        let dirty = CreateRectRgn(0, 0, 0, 0);
        if !dirty.is_null() {
            GetUpdateRgn(window, dirty, 0);
        }
        let mut paint = std::mem::zeroed();
        let target = BeginPaint(window, &mut paint);
        let mut dc = null_mut();
        let buffer = BeginBufferedPaint(
            target,
            &paint.rcPaint,
            BPBF_COMPATIBLEBITMAP,
            null(),
            &mut dc,
        );
        if buffer == 0 {
            dc = target;
        }
        background(window, dc);
        // Paint back to front, including cards behind labels and the help
        // popup above them. Each child keeps its own native input handling.
        let mut child = GetWindow(window, GW_CHILD);
        if !child.is_null() {
            child = GetWindow(child, GW_HWNDLAST);
        }
        while !child.is_null() {
            if IsWindowVisible(child) != 0 {
                let saved = SaveDC(dc);
                paint_child(child, dc);
                RestoreDC(dc, saved);
            }
            child = GetWindow(child, GW_HWNDPREV);
        }
        if buffer != 0 {
            EndBufferedPaint(buffer, 1);
        }
        if !dirty.is_null() {
            RedrawWindow(
                window,
                null(),
                dirty,
                RDW_VALIDATE | RDW_ALLCHILDREN | RDW_NOERASE | RDW_NOFRAME,
            );
            DeleteObject(dirty);
        }
        EndPaint(window, &paint);
    }
}

fn paint_child(child: HWND, dc: HDC) {
    unsafe {
        let r = super::child_bounds(child);
        if IntersectClipRect(dc, r.left, r.top, r.right, r.bottom) <= NULLREGION {
            return;
        }
        OffsetViewportOrgEx(dc, r.left, r.top, null_mut());
        let mut clip = std::mem::zeroed();
        if GetWindowRgnBox(child, &mut clip) != 0
            && IntersectClipRect(dc, clip.left, clip.top, clip.right, clip.bottom) <= NULLREGION
        {
            return;
        }
        if edit(GetDlgCtrlID(child)) {
            let state = SaveDC(dc);
            draw_edit_border(child, dc);
            RestoreDC(dc, state);
            // WM_PRINTCLIENT starts inside the non-client border of the edit.
            let mut inner = std::mem::zeroed();
            GetClientRect(child, &mut inner);
            MapWindowPoints(child, GetParent(child), (&mut inner as *mut RECT).cast(), 2);
            OffsetRect(&mut inner, -r.left, -r.top);
            IntersectClipRect(dc, inner.left, inner.top, inner.right, inner.bottom);
            OffsetViewportOrgEx(dc, inner.left, inner.top, null_mut());
        }
        SendMessageW(child, WM_PRINTCLIENT, dc as usize, PRF_CLIENT as isize);
    }
}

fn background(window: HWND, dc: HDC) {
    unsafe {
        let mut r = std::mem::zeroed();
        GetClientRect(window, &mut r);
        let (work, footer) = layout::workspace(window);
        let p = palette();
        fill(dc, r, p.bg);
        if layout::visible(window, QUESTION) {
            fill(dc, work, mix(p.bg, 0, 74));
        } else {
            let radius = layout::scale(window) * 10 / 96;
            let clip = CreateRoundRectRgn(
                work.left,
                0,
                work.right + radius,
                work.bottom + radius,
                2 * radius,
                2 * radius,
            );
            let saved = SaveDC(dc);
            // Region coordinates are device-relative even for a partial buffer.
            let mut origin = std::mem::zeroed();
            GetWindowOrgEx(dc, &mut origin);
            OffsetRgn(clip, -origin.x, -origin.y);
            ExtSelectClipRgn(dc, clip, RGN_AND);
            DeleteObject(clip);
            gradient(dc, work, p);
            RestoreDC(dc, saved);
        }
        for y in [work.bottom, footer] {
            fill(
                dc,
                RECT {
                    top: y,
                    bottom: y + 1,
                    ..r
                },
                mix(p.bg, p.line, 120),
            );
        }
    }
}

fn backdrop(child: HWND, dc: HDC) {
    unsafe {
        let window = GetParent(child);
        let mut offset = std::mem::zeroed();
        MapWindowPoints(window, child, &mut offset, 1);
        let saved = SaveDC(dc);
        OffsetViewportOrgEx(dc, offset.x, offset.y, null_mut());
        gradient(dc, layout::workspace(window).0, palette());
        RestoreDC(dc, saved);
    }
}

fn text(dc: HDC, mut r: RECT, value: &[u16], color: u32, flags: u32) {
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let draw = |r: &mut RECT, style| {
            DrawTextW(
                dc,
                value.as_ptr().cast_mut(),
                value.len() as i32,
                r,
                flags | DT_NOPREFIX | style,
            )
        };
        if flags & DT_VCENTER != 0 && flags & DT_WORDBREAK != 0 {
            let mut size = r;
            draw(&mut size, DT_CALCRECT);
            r.top += ((r.bottom - size.bottom) / 2).max(0);
        }
        draw(&mut r, 0);
    }
}

fn symbol(dc: HDC, id: i32, x: i32, y: i32, size: i32, color: u32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, (size * 155 / 2400).max(1), color);
        let old = SelectObject(dc, pen);
        let brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
        let at = |v: i32| (v * size + 12) / 24;
        let path = |points: &[(i32, i32)]| {
            let points: Vec<_> = points
                .iter()
                .map(|&(a, b)| POINT {
                    x: x + at(a),
                    y: y + at(b),
                })
                .collect();
            Polyline(dc, points.as_ptr(), points.len() as i32);
        };
        let circle = |a, b, r| {
            Ellipse(
                dc,
                x + at(a - r),
                y + at(b - r),
                x + at(a + r) + 1,
                y + at(b + r) + 1,
            );
        };
        match id {
            GENERAL => {
                for (a, b) in [(10, 7), (15, 17)] {
                    path(&[(3, b), (a - 2, b)]);
                    path(&[(a + 2, b), (21, b)]);
                    circle(a, b, 2);
                }
            }
            RATES => {
                path(&[(3, 7), (21, 7), (16, 2)]);
                path(&[(21, 17), (3, 17), (8, 22)]);
            }
            TOOLTIP => {
                path(&[
                    (5, 4),
                    (19, 4),
                    (21, 6),
                    (21, 16),
                    (19, 18),
                    (11, 18),
                    (6, 22),
                    (6, 18),
                    (3, 17),
                    (3, 6),
                    (5, 4),
                ]);
                path(&[(7, 9), (17, 9)]);
                path(&[(7, 13), (13, 13)]);
            }
            HOTKEYS => {
                path(&[(2, 5), (22, 5), (22, 19), (2, 19), (2, 5)]);
                for a in [6, 10, 14, 18] {
                    path(&[(a, 9), (a + 1, 9)]);
                }
                path(&[(7, 14), (17, 14)]);
            }
            DIAGNOSTICS => path(&[(2, 12), (7, 12), (10, 3), (14, 21), (17, 12), (22, 12)]),
            ABOUT => {
                circle(12, 12, 10);
                path(&[(12, 11), (12, 17)]);
                path(&[(12, 7), (12, 8)]);
            }
            _ => path(&[(6, 10), (12, 16), (18, 10)]),
        }
        SelectObject(dc, brush);
        SelectObject(dc, old);
        DeleteObject(pen);
    }
}

// Use the native thumb and arrow bounds so painting follows Win32 hit testing,
// including drag tracking, page clicks and changes of monitor DPI.
pub(super) fn scrollbar(child: HWND, dc: HDC) {
    unsafe {
        let p = palette();
        let mut r = std::mem::zeroed();
        GetClientRect(child, &mut r);
        fill(dc, r, p.bg);
        let Some(bar) = scrollbar::geometry(child) else {
            return;
        };
        let active = GetCapture() == child;
        let hot = MOTION.get().hover.is_some_and(|(_, id)| id == SCROLL);
        let color = if active {
            p.accent
        } else if hot {
            p.muted
        } else {
            mix(p.bg, p.muted, 104)
        };
        let mid = r.right / 2;
        let half = (r.right / if active || hot { 4 } else { 6 }).max(1);
        let thumb = RECT {
            left: mid - half,
            top: bar.xyThumbTop,
            right: mid + half,
            bottom: bar.xyThumbBottom,
        };
        rounded(dc, thumb, half, color, color);
        let arrow = bar.dxyLineButton / 2;
        let pen = CreatePen(PS_SOLID, (r.right / 12).max(1), color);
        let old = SelectObject(dc, pen);
        for (y, dir) in [(arrow, -1), (r.bottom - arrow, 1)] {
            let d = (r.right / 5).max(1);
            MoveToEx(dc, mid - d, y - dir * d / 2, null_mut());
            LineTo(dc, mid, y + dir * d / 2);
            LineTo(dc, mid + d + 1, y - dir * d / 2);
        }
        SelectObject(dc, old);
        DeleteObject(pen);
    }
}

fn interaction(child: HWND, id: i32, mut bg: u32, p: Palette) -> u32 {
    let m = MOTION.get();
    for (event, leaving) in [(m.hover, false), (m.leaving, true)] {
        if let Some((time, hot)) = event
            && hot == id
        {
            let t = progress(time);
            bg = mix(bg, p.text, if leaving { DURATION - t } else { t } / 10);
        }
    }
    if !is_combo(id) && unsafe { SendMessageW(child, BM_GETSTATE, 0, 0) } as u32 & BST_PUSHED != 0 {
        bg = mix(bg, 0, 16);
    } else if let Some((time, pressed)) = m.pressed
        && pressed == id
    {
        bg = mix(bg, 0, (DURATION - progress(time)) / 10);
    }
    bg
}

pub(in crate::window) fn edit(id: i32) -> bool {
    matches!(id, DELAY | RUB_KZT_EDIT | USD_KZT_EDIT | USD_RUB_EDIT)
}

pub(super) fn inset_edit(child: HWND, r: &mut RECT) {
    unsafe {
        let scale = layout::scale(GetParent(child));
        let x = if GetDlgCtrlID(child) == DELAY { 30 } else { 8 } * scale / 96;
        let dc = GetDC(child);
        let old = SelectObject(dc, SendMessageW(child, WM_GETFONT, 0, 0) as HFONT);
        let mut metrics = std::mem::zeroed();
        GetTextMetricsW(dc, &mut metrics);
        SelectObject(dc, old);
        ReleaseDC(child, dc);
        let y = ((r.bottom - r.top - metrics.tmHeight) / 2).max(0);
        InflateRect(r, -x, -y);
    }
}

pub(super) fn edit_border(child: HWND) {
    unsafe {
        let dc = GetWindowDC(child);
        draw_edit_border(child, dc);
        ReleaseDC(child, dc);
    }
}

fn draw_edit_border(child: HWND, dc: HDC) {
    unsafe {
        let window = GetParent(child);
        let id = GetDlgCtrlID(child);
        let p = palette();
        let px = |v: i32| (v * layout::scale(window) + 48) / 96;
        let mut r = std::mem::zeroed();
        GetWindowRect(child, &mut r);
        OffsetRect(&mut r, -r.left, -r.top);
        let mut inner = r;
        inset_edit(child, &mut inner);
        ExcludeClipRect(dc, inner.left, inner.top, inner.right, inner.bottom);
        let focus = GetFocus() == child;
        let bg = p.card;
        fill(dc, r, bg);
        surface(
            dc,
            r,
            px(6),
            p.field,
            if focus { p.accent } else { p.line },
            if focus { px(2) } else { 1 },
        );
        if id == DELAY {
            let old = SelectObject(
                dc,
                SendDlgItemMessageW(window, STATUS, WM_GETFONT, 0, 0) as HFONT,
            );
            r.right -= px(10);
            text(
                dc,
                r,
                &['м' as u16, 'с' as u16],
                p.muted,
                DT_SINGLELINE | DT_RIGHT | DT_VCENTER,
            );
            SelectObject(dc, old);
        }
    }
}

pub(in crate::window) fn list_item(item: &DRAWITEMSTRUCT) {
    unsafe {
        let child = item.hwndItem;
        if item.itemState & ODS_COMBOBOXEDIT != 0 {
            draw(child, item.hDC, item.CtlID as i32, false);
            return;
        }
        let p = palette();
        let selected = item.itemState & ODS_SELECTED != 0;
        let mut r = item.rcItem;
        fill(item.hDC, r, if selected { p.accent } else { p.field });
        let n = SendMessageW(child, CB_GETLBTEXTLEN, item.itemID as usize, 0);
        if n < 0 {
            return;
        }
        let mut value = vec![0; n as usize + 1];
        SendMessageW(
            child,
            CB_GETLBTEXT,
            item.itemID as usize,
            value.as_mut_ptr() as isize,
        );
        r.left += layout::scale(GetParent(child)) / 12;
        text(
            item.hDC,
            r,
            &value[..n as usize],
            if selected { p.bg } else { p.text },
            DT_SINGLELINE | DT_VCENTER,
        );
    }
}

pub(super) fn draw(child: HWND, dc: HDC, id: i32, button: bool) {
    unsafe {
        let window = GetParent(child);
        let mut r = std::mem::zeroed();
        GetClientRect(child, &mut r);
        let p = palette();
        let px = |v: i32| (v * layout::scale(window) + 48) / 96;
        let saved = SaveDC(dc);
        SelectObject(dc, SendMessageW(child, WM_GETFONT, 0, 0) as HFONT);
        let focused = GetFocus() == child;
        let border = if focused { p.accent } else { p.line };
        let stroke = if focused { px(2) } else { 1 };
        let mut value = label(child);
        if id == REPOSITORY && r.right < px(350) {
            value = "Проект на GitHub".encode_utf16().collect();
        }
        let mut fg = if IsWindowEnabled(child) == 0 {
            p.muted
        } else {
            p.text
        };
        let mut flags = DT_SINGLELINE | DT_VCENTER | DT_CENTER;
        let general = checked(window, GENERAL);
        let mut bg = p.bg;
        if id == ROTOR {
            backdrop(child, dc);
            DrawIconEx(
                dc,
                0,
                0,
                SendMessageW(child, STM_GETICON, 0, 0) as HICON,
                r.right,
                r.bottom,
                0,
                null_mut(),
                DI_NORMAL,
            );
        } else if is_section(id) {
            let on = checked(window, id);
            fill(dc, r, p.bg);
            bg = interaction(child, id, if on { p.hover } else { p.bg }, p);
            surface(
                dc,
                r,
                px(6),
                bg,
                if focused { p.accent } else { bg },
                stroke,
            );
            if on {
                let top = (r.bottom - px(21)) / 2;
                rounded(
                    dc,
                    RECT {
                        left: 0,
                        top,
                        right: px(3),
                        bottom: top + px(21),
                    },
                    px(2),
                    p.accent,
                    p.accent,
                );
            }
            let small = r.right <= px(50);
            let compact = r.right <= px(150);
            let x = if small {
                (r.right - px(20)) / 2
            } else if compact {
                px(6)
            } else {
                px(14)
            };
            symbol(
                dc,
                id,
                x,
                (r.bottom - px(20)) / 2,
                px(20),
                if on { p.accent } else { fg },
            );
            r.left = if small {
                r.right
            } else {
                x + px(if compact { 27 } else { 33 })
            };
            if compact && !small {
                r.right -= px(6);
            }
            flags = DT_WORDBREAK | DT_VCENTER;
        } else if matches!(id, STATUS | RECOGNITION_STATUS | RATE_STATUS) {
            fill(dc, r, p.bg);
            let color = if GetWindowLongPtrW(child, GWLP_USERDATA) != 0 {
                p.error
            } else {
                0x96c548
            };
            let top = (r.bottom - px(8)) / 2;
            rounded(
                dc,
                RECT {
                    left: 0,
                    top,
                    right: px(8),
                    bottom: top + px(8),
                },
                px(4),
                color,
                color,
            );
            r.left = px(15);
            fg = p.muted;
            flags = DT_SINGLELINE | DT_VCENTER;
        } else if id == DRAFT {
            fill(dc, r, p.bg);
            flags = DT_SINGLELINE | DT_VCENTER;
        } else if id == DIALOG_PANEL {
            fill(dc, r, mix(p.bg, 0, 74));
            rounded(dc, r, px(14), p.card, p.line);
        } else if id == help::CARD {
            fill(dc, r, p.bg);
            rounded(dc, r, px(8), p.field, p.line);
            InflateRect(&mut r, -px(16), -px(10));
            bg = p.field;
            flags = DT_WORDBREAK | DT_VCENTER;
        } else if ROWS.iter().any(|row| row.0 == id) || RATE_CARDS.contains(&id) {
            backdrop(child, dc);
            rounded(dc, r, px(8), p.card, p.line);
        } else if ROWS.iter().any(|row| row.1 == id)
            || PAIRS.iter().any(|pair| pair.2 == id)
            || id == QUESTION
        {
            bg = p.card;
            fill(dc, r, bg);
            if id == QUESTION && Dialog::current(window) == Some(Dialog::Error) {
                fg = p.error;
            }
            flags = DT_WORDBREAK | DT_VCENTER;
        } else if button
            && GetWindowLongW(child, GWL_STYLE) as u32 & BS_TYPEMASK as u32
                == BS_AUTOCHECKBOX as u32
        {
            if id == STARTUP || PAIRS.iter().any(|pair| pair.0 == id) {
                bg = p.card;
                fill(dc, r, bg);
            } else {
                backdrop(child, dc);
            }
            let size = px(21);
            let left = if id == STARTUP {
                (r.right - size) / 2
            } else {
                px(4)
            };
            let top = (r.bottom - size) / 2;
            let mark = RECT {
                left,
                top,
                right: left + size,
                bottom: top + size,
            };
            let on = checked(window, id);
            let color = interaction(child, id, if on { p.accent } else { p.field }, p);
            if focused {
                let mut focus = mark;
                InflateRect(&mut focus, px(4), px(4));
                surface(dc, focus, px(5), bg, p.accent, stroke);
            }
            rounded(dc, mark, px(2), color, if on { color } else { p.muted });
            if on {
                let pen = CreatePen(PS_SOLID, px(3), p.bg);
                let old = SelectObject(dc, pen);
                MoveToEx(dc, left + px(4), top + px(11), null_mut());
                LineTo(dc, left + px(9), top + px(16));
                LineTo(dc, left + px(17), top + px(5));
                SelectObject(dc, old);
                DeleteObject(pen);
            }
            r.left = if id == STARTUP {
                r.right
            } else {
                size + px(11)
            };
            flags = DT_SINGLELINE | DT_VCENTER;
        } else if button || is_combo(id) {
            let help = help::is_button(id);
            let primary = matches!(id, SAVE | TO_TRAY | SAVE_EXIT)
                || direction(id).is_some() && checked(window, id);
            if matches!(id, SAVE | DISCARD) {
                fill(dc, r, p.bg);
            } else if general
                || matches!(id, TO_TRAY | QUIT | SAVE_EXIT | DISCARD_EXIT | IDCANCEL)
                || PAIRS.iter().any(|pair| help::button(pair.0) == id)
            {
                fill(dc, r, p.card);
            } else {
                backdrop(child, dc);
            }
            bg = interaction(child, id, if primary { p.accent } else { p.field }, p);
            surface(
                dc,
                r,
                if help { r.bottom / 2 } else { px(6) },
                bg,
                if primary && focused { p.text } else { border },
                stroke,
            );
            if primary {
                fg = p.bg;
            } else if help {
                fg = p.accent;
            }
            if is_combo(id) {
                symbol(
                    dc,
                    id,
                    r.right - px(17),
                    (r.bottom - px(15)) / 2,
                    px(15),
                    fg,
                );
                if id != WINDOW_THEME {
                    r.left += px(9);
                    r.right -= px(17);
                    flags = DT_SINGLELINE | DT_VCENTER;
                }
            }
        } else {
            backdrop(child, dc);
            flags = match id {
                HEADING | STEAM_GROUP | APP_GROUP => DT_SINGLELINE | DT_VCENTER,
                _ => DT_WORDBREAK,
            };
            if shortcuts::rows().any(|row| row.warning == id) {
                fg = p.error;
            }
        }
        if r.left < r.right && !value.is_empty() {
            text(dc, r, &value, fade(id, bg, fg), flags);
        }
        RestoreDC(dc, saved);
    }
}
