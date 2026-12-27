use super::*;
use windows_sys::Win32::{Foundation::POINT, UI::Controls::SetScrollInfo};

pub(super) const SCROLL: i32 = 83;
const MIN_WIDTH: i32 = 360;
const MIN_HEIGHT: i32 = 400;

// Per-window LONG slots. Keep the unrounded source size across DPI changes.
const DPI: i32 = 0;
const BASE_DPI: i32 = 4;
const BASE_WIDTH: i32 = 8;
const BASE_HEIGHT: i32 = 12;
const RESCALING: i32 = 16;
const NAV_WIDTH: i32 = 20;
const VIEWPORT: i32 = 24;
const FOOTER: i32 = 28;
pub(super) const EXTRA_BYTES: i32 = 32;

pub(super) fn workspace(window: HWND) -> (RECT, i32) {
    unsafe {
        let mut r = std::mem::zeroed();
        GetClientRect(window, &mut r);
        r.left = GetWindowLongW(window, NAV_WIDTH);
        r.bottom = GetWindowLongW(window, VIEWPORT);
        (r, GetWindowLongW(window, FOOTER))
    }
}

pub(super) fn dpi(window: HWND) -> u32 {
    unsafe {
        match GetWindowLongW(window, DPI) {
            0 => GetDpiForWindow(window).max(96),
            value => value as u32,
        }
    }
}

fn scaled_size(window: HWND, r: RECT, old: u32, next: u32, resizing: bool) -> POINT {
    unsafe {
        let width = r.right - r.left;
        let height = r.bottom - r.top;
        let base = GetWindowLongW(window, BASE_DPI);
        let scale = |v: i32, from: i32, to: u32| (v * to as i32 + from / 2) / from;
        // A duplicate WM_SIZE must not replace the original with rounded pixels.
        if base != 0 {
            let size = POINT {
                x: scale(GetWindowLongW(window, BASE_WIDTH), base, next),
                y: scale(GetWindowLongW(window, BASE_HEIGHT), base, next),
            };
            if !resizing || (size.x, size.y) == (width, height) {
                return size;
            }
        }
        let source = if resizing { next } else { old } as i32;
        SetWindowLongW(window, BASE_WIDTH, width);
        SetWindowLongW(window, BASE_HEIGHT, height);
        SetWindowLongW(window, BASE_DPI, source);
        POINT {
            x: scale(width, source, next),
            y: scale(height, source, next),
        }
    }
}

pub(super) fn on_geometry(window: HWND, msg: u32, proposed: Option<&mut RECT>) {
    unsafe {
        let mut r = std::mem::zeroed();
        if GetWindowLongW(window, RESCALING) != 0 || GetWindowRect(window, &mut r) == 0 {
            return;
        }
        let old = dpi(window);
        if let Some(bounds) = proposed.as_deref() {
            // Windows can keep proposing the drag's original size.
            let w = r.right - r.left;
            let h = r.bottom - r.top;
            r.left = bounds.left + (bounds.right - bounds.left - w) / 2;
            r.top = bounds.top;
            r.right = r.left + w;
            r.bottom = r.top + h;
        }
        let screens = placement::monitors();
        let next = placement::dominant_dpi(r, old, &screens);
        if next == old && matches!(msg, WM_MOVE | WM_MOVING) {
            if let Some(bounds) = proposed {
                *bounds = r;
            }
            return;
        }
        SetWindowLongW(window, DPI, next as i32);
        let offset = scroll(window).nPos * next as i32 / old as i32;
        if IsZoomed(window) == 0 {
            let size = scaled_size(window, r, old, next, msg == WM_SIZE);
            if next != old && msg != WM_SIZE {
                let target = placement::resized(r, size.x, size.y, next, &screens);
                if let Some(bounds) = proposed {
                    *bounds = target;
                }
                SetWindowLongW(window, RESCALING, 1);
                SetWindowPos(
                    window,
                    null_mut(),
                    target.left,
                    target.top,
                    size.x,
                    size.y,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS,
                );
                SetWindowLongW(window, RESCALING, 0);
            }
        }
        reflow(window, offset);
        if next != old || msg == WM_SIZE {
            RedrawWindow(
                window,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
    }
}

pub(super) fn minimum(window: HWND) -> POINT {
    size(window, MIN_WIDTH, MIN_HEIGHT)
}

fn work_area(window: HWND) -> Option<RECT> {
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            &mut info,
        ) != 0)
            .then_some(info.rcWork)
    }
}

fn size(window: HWND, width: i32, height: i32) -> POINT {
    unsafe {
        let dpi = dpi(window);
        let mut frame: RECT = std::mem::zeroed();
        AdjustWindowRectExForDpi(&mut frame, STYLE, 0, 0, dpi);
        let mut result = POINT {
            x: width * dpi as i32 / 96 + frame.right - frame.left,
            y: height * dpi as i32 / 96 + frame.bottom - frame.top,
        };
        if let Some(work) = work_area(window) {
            result.x = result.x.min(work.right - work.left);
            result.y = result.y.min(work.bottom - work.top);
        }
        result
    }
}

pub(super) fn initial_size(window: HWND, restored: bool) {
    unsafe {
        let mut r = std::mem::zeroed();
        GetWindowRect(window, &mut r);
        let mut s = if restored {
            minimum(window)
        } else {
            size(window, 1018, 670)
        };
        if restored {
            s.x = s.x.max(r.right - r.left);
            s.y = s.y.max(r.bottom - r.top);
        }
        if let Some(work) = work_area(window) {
            r.left = r.left.min(work.right - s.x).max(work.left);
            r.top = r.top.min(work.bottom - s.y).max(work.top);
        }
        SetWindowPos(
            window,
            null_mut(),
            r.left,
            r.top,
            s.x,
            s.y,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub(super) fn scroll(window: HWND) -> SCROLLINFO {
    unsafe {
        let mut bar: SCROLLINFO = std::mem::zeroed();
        bar.cbSize = size_of::<SCROLLINFO>() as u32;
        bar.fMask = SIF_ALL;
        GetScrollInfo(GetDlgItem(window, SCROLL), SB_CTL, &mut bar);
        bar
    }
}

// Resizing or wrapping a status line can move the focused field and its help.
pub(super) fn reflow(window: HWND, offset: i32) {
    unsafe {
        // Only restore help that was still open before the layout change.
        let focus = GetFocus();
        let restore_help = help::open_for(window, focus);
        layout(window, offset);
        reveal_focus(window);
        if restore_help && GetFocus() == focus {
            help::show(focus);
        }
    }
}

pub fn reveal_focus(window: HWND) {
    unsafe {
        let child = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus();
        if GetParent(child) != window
            || matches!(GetDlgCtrlID(child), SAVE | DISCARD)
            || IsWindowVisible(GetDlgItem(window, SCROLL)) == 0
        {
            return;
        }
        let mut rect = std::mem::zeroed();
        GetWindowRect(child, &mut rect);
        let mut origin = std::mem::zeroed();
        ClientToScreen(window, &mut origin);
        let bar = scroll(window);
        let delta =
            (rect.top - origin.y).min(0) + (rect.bottom - origin.y - bar.nPage as i32).max(0);
        if delta != 0 {
            layout(window, bar.nPos + delta);
        }
    }
}

pub(super) fn on_scroll(window: HWND, msg: u32, wp: usize) {
    let bar = scroll(window);
    let line = dpi(window) as i32 / 3;
    let pos = if msg == WM_MOUSEWHEEL {
        bar.nPos - (wp >> 16) as i16 as i32 * line / 40
    } else {
        match wp as u16 as i32 {
            SB_TOP => 0,
            SB_BOTTOM => bar.nMax,
            SB_LINEUP => bar.nPos - line,
            SB_LINEDOWN => bar.nPos + line,
            SB_PAGEUP => bar.nPos - bar.nPage as i32,
            SB_PAGEDOWN => bar.nPos + bar.nPage as i32,
            SB_THUMBTRACK | SB_THUMBPOSITION => bar.nTrackPos,
            _ => return,
        }
    };
    let last = (bar.nMax + 1 - bar.nPage as i32).max(bar.nMin);
    let pos = pos.clamp(bar.nMin, last);
    if pos != bar.nPos {
        layout(window, pos);
    }
}

fn update_icons(window: HWND, scale: i32) {
    use crate::icon::Icon::PriceLens;
    let px = |v: i32| (v * scale + 48) / 96;
    replace_rotor(window, PriceLens.load(px(96)));
    replace_window_icon(window, ICON_SMALL, PriceLens.load(px(16)));
    replace_window_icon(window, ICON_BIG, PriceLens.load(px(32)));
}

fn update_fonts_and_icons(window: HWND, scale: i32, small: bool) {
    unsafe {
        let header = GetDlgItem(window, HEADING);
        let scale_changed = GetWindowLongPtrW(header, GWLP_USERDATA) != scale as isize;
        if scale_changed {
            SetWindowLongPtrW(header, GWLP_USERDATA, scale as isize);
            update_icons(window, scale);
        } else if GetWindowLongPtrW(GetDlgItem(window, APP_GROUP), GWLP_USERDATA) == small as isize
        {
            return;
        }
        SetWindowLongPtrW(GetDlgItem(window, APP_GROUP), GWLP_USERDATA, small as isize);
        let px = |v: i32| (v * scale + 48) / 96;
        let font = |size, weight| {
            CreateFontW(
                -px(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                0,
                0,
                CLEARTYPE_QUALITY.into(),
                0,
                if weight == 600 {
                    w!("Segoe UI Semibold")
                } else {
                    w!("Segoe UI")
                },
            )
        };
        let title = font(if small { 22 } else { 29 }, 600);
        let caption = font(13, 400);
        let group = font(14, 600);
        let strong = font(15, 600);
        let section = font(21, 600);
        let body = font(14, 400);
        let old = current_fonts(window);

        let mut child = GetWindow(window, GW_CHILD);
        while !child.is_null() {
            let face = match GetDlgCtrlID(child) {
                HEADING => title,
                QUESTION => section,
                STATUS | RATE_STATUS | RECOGNITION_STATUS => caption,
                STEAM_GROUP | APP_GROUP | REGION_GROUP | RESULT_GROUP | PERFORMANCE_GROUP
                | SAVE | TO_TRAY | SAVE_EXIT => group,
                RECOGNITION_LABEL | STARTUP_LABEL | DELAY_LABEL | WINDOW_THEME_LABEL => strong,
                _ => body,
            };
            SendMessageW(child, WM_SETFONT, face as usize, 0);
            if is_combo(GetDlgCtrlID(child)) {
                SendMessageW(child, CB_SETITEMHEIGHT, usize::MAX, (px(35) - 6) as isize);
                SendMessageW(child, CB_SETITEMHEIGHT, 0, px(28) as isize);
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
        release_fonts(old);
    }
}

pub(super) fn visible(window: HWND, id: i32) -> bool {
    unsafe { GetWindowLongW(GetDlgItem(window, id), GWL_STYLE) as u32 & WS_VISIBLE != 0 }
}

pub(super) fn scale(window: HWND) -> i32 {
    unsafe { (GetWindowLongPtrW(GetDlgItem(window, HEADING), GWLP_USERDATA) as i32).max(1) }
}

fn measure(child: HWND, width: Option<i32>) -> RECT {
    unsafe {
        let dc = GetDC(child);
        let old = SelectObject(dc, SendMessageW(child, WM_GETFONT, 0, 0) as HFONT);
        let mut text = label(child);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: width.unwrap_or_default(),
            bottom: 0,
        };
        if !text.is_empty() {
            let flags = if width.is_some() {
                DT_WORDBREAK
            } else {
                DT_SINGLELINE
            };
            DrawTextW(
                dc,
                text.as_mut_ptr(),
                text.len() as i32,
                &mut r,
                flags | DT_NOPREFIX | DT_CALCRECT,
            );
        }
        SelectObject(dc, old);
        ReleaseDC(child, dc);
        r
    }
}

fn wrapped_height(window: HWND, id: i32, width: i32) -> i32 {
    let scale = scale(window);
    let r = measure(unsafe { GetDlgItem(window, id) }, Some(width * scale / 96));
    (r.bottom * 96 + scale - 1) / scale + 3
}

pub(super) fn set_diagnostic_text(window: HWND, id: i32, text: &str) {
    unsafe {
        if !visible(window, id) || IsIconic(window) != 0 || !diagnostics_selected(window) {
            set_text(window, id, text);
            return;
        }
        let child = GetDlgItem(window, id);
        let mut area = std::mem::zeroed();
        GetClientRect(child, &mut area);
        let height = || measure(child, Some(area.right)).bottom;
        let previous = height();
        set_text(window, id, text);
        if height() != previous {
            layout(window, scroll(window).nPos);
        }
    }
}

pub(super) fn layout(window: HWND, offset: i32) {
    unsafe {
        help::dismiss(window);
        let (previous, old_footer) = workspace(window);
        let mut client = std::mem::zeroed();
        GetClientRect(window, &mut client);
        let scale = (dpi(window) as i32)
            .min(client.right * 96 / MIN_WIDTH)
            .min(client.bottom * 96 / MIN_HEIGHT)
            .max(1);
        let px = |v: i32| (v * scale + 48) / 96;
        let width = client.right * 96 / scale;
        let compact = width <= 740;
        let small = width <= 490;
        update_fonts_and_icons(window, scale, small);
        let fixed = |id, x, y, w, h| {
            MoveWindow(GetDlgItem(window, id), x, y, w, h, 0);
        };
        let margin = px(if compact { 8 } else { 20 });
        let gap = px(if compact { 12 } else { 24 });
        let mut x = margin;
        let mut y = 0;
        let statuses = [STATUS, RECOGNITION_STATUS, RATE_STATUS].map(|id| {
            let w = measure(GetDlgItem(window, id), None).right + px(17);
            if x > margin && x + w > client.right - margin {
                x = margin;
                y += px(25);
            }
            let item = (id, x, y, w);
            x += w + gap;
            item
        });
        let footer = client.bottom - y - px(if compact { 37 } else { 45 });
        for (id, x, y, w) in statuses {
            fixed(
                id,
                x,
                footer + y + px(if compact { 8 } else { 12 }),
                w,
                px(21),
            );
        }
        let draft = visible(window, SAVE);
        let viewport = footer
            - if draft {
                px(if compact { 52 } else { 60 })
            } else {
                0
            };
        ShowWindow(
            GetDlgItem(window, DRAFT),
            if visible(window, DISCARD) && !compact {
                SW_SHOWNA
            } else {
                SW_HIDE
            },
        );
        if draft {
            let top = viewport + px(if compact { 9 } else { 13 });
            let x = client.right - margin - px(110);
            fixed(SAVE, x, top, px(110), px(35));
            fixed(DISCARD, x - px(184), top, px(174), px(35));
            fixed(DRAFT, margin, top, px(200), px(35));
        }
        let dialog = Dialog::current(window);
        let nav = if dialog.is_some() {
            0
        } else if small {
            50
        } else if compact {
            160
        } else {
            225
        };
        SetWindowLongW(window, NAV_WIDTH, px(nav));
        SetWindowLongW(window, VIEWPORT, viewport);
        SetWindowLongW(window, FOOTER, footer);
        let inset = px(if compact { 5 } else { 12 });
        let first = px(if compact { 18 } else { 26 });
        if dialog.is_none() {
            let extra = if compact && !small { px(16) } else { 0 };
            let max_step = px(if compact { 43 } else { 47 });
            let step =
                |height: i32| ((height - first - extra) / SECTIONS.len() as i32).min(max_step);
            if step(viewport) != step(previous.bottom) {
                redraw(
                    window,
                    RECT {
                        left: 0,
                        top: 0,
                        right: px(nav),
                        bottom: viewport,
                    },
                );
            }
            let step = step(viewport);
            let mut top = first;
            for (id, _) in SECTIONS {
                let height = step + if id == HOTKEYS { extra } else { 0 };
                fixed(id, inset, top, px(nav) - 2 * inset, height - px(4));
                top += height;
            }
        }
        let padding = if small {
            10
        } else if compact {
            15
        } else {
            width / 25
        };
        let width = width - nav;
        let height = viewport * 96 / scale;
        let mut items = page(window, width, height, dialog, padding);
        let extent = |items: &[(i32, i32, i32, i32, i32)]| {
            items
                .iter()
                .map(|&(id, _, y, _, h)| {
                    let h = if is_combo(id) { 35 } else { h };
                    px(y + h + 12)
                })
                .max()
                .unwrap_or(0)
        };
        let bar = GetDlgItem(window, SCROLL);
        let need_scroll = extent(&items) > viewport;
        if need_scroll {
            items = page(window, width - 18, height, dialog, padding);
            fixed(SCROLL, client.right - px(18), 0, px(18), viewport);
        }
        ShowWindow(bar, if need_scroll { SW_SHOWNA } else { SW_HIDE });
        let mut info = scroll(window);
        info.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
        info.nMin = 0;
        info.nMax = extent(&items) - 1;
        info.nPage = viewport as u32;
        info.nPos = offset;
        // The themed bar repaints with the page below. Avoid a native repaint in between.
        let shift = SetScrollInfo(bar, SB_CTL, &info, 0);
        for (id, x, y, w, h) in items {
            let child = GetDlgItem(window, id);
            let top = px(y) - shift;
            if is_combo(id) {
                // The requested height includes the dropdown. During WM_SIZE
                // Win32 repaints that whole rectangle, even with SWP_NOREDRAW.
                // Size it above the viewport and only move the collapsed field.
                let mut r = std::mem::zeroed();
                GetWindowRect(child, &mut r);
                let resize = r.right - r.left != px(w) || r.bottom - r.top != px(35);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW;
                if resize {
                    MoveWindow(child, px(nav + x), -px(h), px(w), px(h), 0);
                }
                SetWindowPos(
                    child,
                    null_mut(),
                    px(nav + x),
                    top,
                    0,
                    0,
                    flags | SWP_NOSIZE,
                );
            } else {
                MoveWindow(child, px(nav + x), top, px(w), px(h), 0);
            }
            // Child windows share the dialog parent for keyboard navigation.
            // Clip their paint and hit targets above the fixed status area.
            let region = if top + px(h) > viewport {
                CreateRectRgn(0, 0, px(w), (viewport - top).max(0))
            } else {
                null_mut()
            };
            if SetWindowRgn(child, region, 0) == 0 && !region.is_null() {
                DeleteObject(region);
            }
        }
        if previous.left != px(nav) || old_footer != footer {
            redraw(window, client);
        } else {
            redraw_page(window);
            if previous.bottom != viewport {
                // Include the old and new action bar, even when it has just disappeared.
                redraw(
                    window,
                    RECT {
                        top: viewport.min(previous.bottom),
                        bottom: footer,
                        ..client
                    },
                );
            }
        }
    }
}

pub(super) fn redraw_page(window: HWND) {
    redraw(window, workspace(window).0);
}

pub(super) fn redraw_statuses(window: HWND) {
    let mut client = unsafe { std::mem::zeroed() };
    unsafe {
        GetClientRect(window, &mut client);
    }
    client.top = workspace(window).1;
    redraw(window, client);
}

fn redraw(window: HWND, area: RECT) {
    unsafe {
        RedrawWindow(
            window,
            &area,
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
        );
    }
}

fn page(
    window: HWND,
    width: i32,
    height: i32,
    dialog: Option<Dialog>,
    padding: i32,
) -> Vec<(i32, i32, i32, i32, i32)> {
    let w = width - 2 * padding;
    let narrow = w < 702;
    if let Some(dialog) = dialog {
        let panel = (width - 24).min(500);
        let x = (width - panel) / 2;
        let actions = dialog.actions();
        let title = wrapped_height(window, QUESTION, panel - 52).max(32);
        let h = title + 65 + 45 * actions.len() as i32;
        let y = ((height - h) / 2).max(8);
        let button_x = (width - 250) / 2;
        let mut items = vec![
            (DIALOG_PANEL, x, y, panel, h),
            (QUESTION, x + 26, y + 24, panel - 52, title),
        ];
        for (row, &id) in actions.iter().rev().enumerate() {
            items.push((id, button_x, y + h - 61 - 45 * row as i32, 250, 35));
        }
        return items;
    }
    let heading_width = if checked(window, DIAGNOSTICS) && w >= 480 {
        w - 230
    } else {
        w
    };
    let mut items = vec![(
        HEADING,
        padding,
        if padding <= 15 { 15 } else { 21 },
        heading_width,
        44,
    )];
    if checked(window, GENERAL) {
        let compact = w <= 440;
        let stacked = w <= 338;
        let gap = if compact { 9 } else { 16 };
        let inset = if compact { 11 } else { 17 };
        let control = if stacked {
            w - 2 * inset
        } else if compact {
            140
        } else {
            160
        };
        let x = padding + w - inset - control;
        let question = if stacked {
            padding + w - inset - 22
        } else {
            x - gap - 22
        };
        let mut y = if padding <= 15 { 98 } else { 104 };
        for (card, label, field) in ROWS {
            if matches!(field, RECOGNITION | STARTUP) {
                if field == STARTUP {
                    y += 19;
                }
                items.push((
                    if field == STARTUP {
                        APP_GROUP
                    } else {
                        STEAM_GROUP
                    },
                    padding,
                    y,
                    w,
                    21,
                ));
                y += 29;
            }
            let label_w = question - gap - padding - inset;
            let lines = wrapped_height(window, label, label_w);
            let h = if stacked {
                lines + 68
            } else {
                (lines + 2 * inset).max(72)
            };
            let cy = if stacked {
                y + inset + lines / 2
            } else {
                y + h / 2
            };
            let fy = if stacked { y + h - 29 } else { cy };
            let label_h = if stacked { lines } else { h - 12 };
            items.extend([
                (card, padding, y, w, h),
                (label, padding + inset, cy - label_h / 2, label_w, label_h),
                (help::button(field), question, cy - 10, 21, 21),
                if field == STARTUP {
                    (field, x + (control - 30) / 2, fy - 15, 30, 30)
                } else {
                    (
                        field,
                        x,
                        fy - 17,
                        control,
                        if is_combo(field) { 160 } else { 35 },
                    )
                },
            ]);
            y += h + 5;
        }
    } else if checked(window, RATES) {
        items.push((UPDATE, padding + w - 170, 80, 170, 35));
        let mut y = 132;
        for (card, (check, edit, value, _)) in RATE_CARDS.into_iter().zip(PAIRS) {
            let inset = if w < 300 { 8 } else { 16 };
            let inner = w - 2 * inset;
            let stacked = inner < 580;
            let label_width = if stacked { inner } else { inner - 274 };
            let lines = wrapped_height(window, value, label_width).max(44);
            let h = lines + 24 + if stacked { 43 } else { 0 };
            let x = padding + inset + if stacked { 0 } else { inner - 256 };
            let top = if stacked {
                y + 20 + lines
            } else {
                y + (h - 35) / 2
            };
            items.extend([
                (card, padding, y, w, h),
                (value, padding + inset, y + 12, label_width, lines),
                (check, x, top, 96, 35),
                (edit, x + 100, top, 124, 35),
                (help::button(check), x + 234, top + 7, 21, 21),
            ]);
            y += h + 8;
        }
        items.push((
            NOTICE,
            padding,
            y,
            w,
            wrapped_height(window, NOTICE, w).max(110),
        ));
    } else if checked(window, TOOLTIP) {
        let col = if narrow { w } else { 330 };
        let stacked = col < 310;
        let mut y = 84;
        for (label, id) in [
            (FONT_LABEL, FONT),
            (THEME_LABEL, THEME),
            (TRANSPARENCY_LABEL, TRANSPARENCY),
            (POSITION_LABEL, POSITION),
            (PRECISION_LABEL, PRECISION),
        ] {
            items.extend([
                (label, padding, y + 7, 130, 26),
                (help::button(id), padding + col - 21, y + 7, 21, 21),
            ]);
            let left = if stacked {
                y += 36;
                0
            } else {
                136
            };
            let x = padding + left;
            let width = col - left - if stacked { 0 } else { 32 };
            match id {
                FONT | TRANSPARENCY => {
                    let output = if id == FONT { FONT_VALUE } else { ALPHA_VALUE };
                    items.push((id, x, y, width - 48, 35));
                    items.push((output, x + width - 44, y + 7, 44, 26));
                }
                POSITION => {
                    let cell = width / 3;
                    for (i, (button, _, _)) in DIRECTIONS.into_iter().enumerate() {
                        let i = i as i32;
                        items.push((button, x + i % 3 * cell, y + i / 3 * 39, cell - 4, 35));
                    }
                    y += 39;
                }
                _ => items.push((id, x, y, width, 260)),
            }
            y += 46;
        }
        items.push((SAVINGS, padding, y, col - 32, 35));
        items.push((help::button(SAVINGS), padding + col - 21, y + 7, 21, 21));
        items.push((RESET_TOOLTIP, padding, y + 46, col, 35));
        let (x, y) = if narrow { (0, y + 101) } else { (352, 84) };
        let width = w - x;
        let stacked = width < 248;
        items.push((
            EXAMPLE,
            padding + x,
            y,
            if stacked { width } else { width - 96 },
            130,
        ));
        let y = if stacked {
            items.push((CURRENCY, padding + x, y + 46, width, 150));
            y + 92
        } else {
            items.push((CURRENCY, padding + w - 86, y, 86, 150));
            y + 46
        };
        let min_height = if width < 350 { 480 } else { 384 };
        items.push((
            PREVIEW,
            padding + x,
            y,
            width,
            (height - y - 12).max(min_height),
        ));
    } else if checked(window, HOTKEYS) {
        let h = wrapped_height(window, KEY_HELP, w);
        items.push((KEY_HELP, padding, 84, w, h));
        let mut y = 84 + h + 16;
        for row in shortcuts::rows() {
            let stacked = w < 760;
            let col = if stacked { w } else { w - 464 };
            items.push((row.label, padding, y + 5, col - 33, 28));
            items.push((help::button(row.key), padding + col - 21, y + 5, 21, 21));
            let x = if stacked {
                y += 34;
                padding
            } else {
                padding + col + 16
            };
            let width = w.min(448);
            let actions = if width < 436 {
                items.push((row.key, x, y, width, 34));
                y += 42;
                x
            } else {
                items.push((row.key, x, y, width - 264, 34));
                x + width - 256
            };
            items.push((row.disable, actions, y, 112, 34));
            items.push((row.reset, actions + 120, y, 136, 34));
            y += 40;
            let h = if input(window, row.warning).as_deref() == Some("") {
                0
            } else {
                wrapped_height(window, row.warning, w)
            };
            items.push((row.warning, padding, y, w, h));
            y += h + 8;
        }
    } else if checked(window, DIAGNOSTICS) {
        let mut y = if w < 480 { 132 } else { 84 };
        items.push((
            STOP_DIAGNOSTICS,
            padding + w - 216,
            if w < 480 { 80 } else { 26 },
            216,
            35,
        ));
        for (id, gap) in [
            (GUIDE, 14),
            (REGION_GROUP, 6),
            (FRAGMENT, 8),
            (BOUNDS, 16),
            (RESULT_GROUP, 6),
            (DETAILS, 16),
            (PERFORMANCE_GROUP, 6),
            (RESOURCES, 6),
            (TIMINGS, 0),
        ] {
            let h = match id {
                FRAGMENT => (height / 5).clamp(110, 240),
                DETAILS => wrapped_height(window, id, w).max(44),
                _ => wrapped_height(window, id, w),
            };
            items.push((id, padding, y, w, h));
            y += h + gap;
        }
    } else if checked(window, ABOUT) {
        let (x, y) = if narrow { (0, 200) } else { (120, 84) };
        let h = wrapped_height(window, INFO, w - x);
        items.extend([
            (ROTOR, padding, 84, 96, 96),
            (INFO, padding + x, y, w - x, h),
            (REPOSITORY, padding + x, y + h + 16, (w - x).min(390), 38),
        ]);
    }
    items
}
