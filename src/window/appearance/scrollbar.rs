use super::*;

// Win32 paints a system-coloured thumb directly during its modal tracking loop,
// bypassing WM_PAINT. Keep its range, geometry and accessibility, but handle
// pointer tracking here so the themed bar stays visible throughout a drag.
#[derive(Clone, Copy, PartialEq)]
enum Press {
    Thumb(i32),
    Step(i32),
}

thread_local! {
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
}
const REPEAT: usize = 1;

pub(super) fn geometry(child: HWND) -> Option<SCROLLBARINFO> {
    unsafe {
        let mut bar: SCROLLBARINFO = std::mem::zeroed();
        bar.cbSize = size_of::<SCROLLBARINFO>() as u32;
        (GetScrollBarInfo(child, OBJID_CLIENT, &mut bar) != 0).then_some(bar)
    }
}

fn hit(bar: &SCROLLBARINFO, y: i32) -> Option<Press> {
    let height = bar.rcScrollBar.bottom - bar.rcScrollBar.top;
    if !(0..height).contains(&y) {
        return None;
    }
    Some(if y < bar.dxyLineButton {
        Press::Step(SB_LINEUP)
    } else if y >= height - bar.dxyLineButton {
        Press::Step(SB_LINEDOWN)
    } else if y < bar.xyThumbTop {
        Press::Step(SB_PAGEUP)
    } else if y >= bar.xyThumbBottom {
        Press::Step(SB_PAGEDOWN)
    } else {
        Press::Thumb(y - bar.xyThumbTop)
    })
}

fn drag(window: HWND, bar: &SCROLLBARINFO, y: i32, grab: i32) {
    let height = bar.rcScrollBar.bottom - bar.rcScrollBar.top;
    let travel = height - 2 * bar.dxyLineButton - (bar.xyThumbBottom - bar.xyThumbTop);
    if travel <= 0 {
        return;
    }
    let info = layout::scroll(window);
    let range = (info.nMax + 1 - info.nPage as i32).max(0);
    let top = (y - grab - bar.dxyLineButton).clamp(0, travel);
    let offset = (top * range + travel / 2) / travel;
    if offset != info.nPos {
        layout(window, offset);
    }
}

pub(super) fn pointer(child: HWND, msg: u32, wp: usize, lp: isize) -> bool {
    unsafe {
        let window = GetParent(child);
        let y = (lp >> 16) as i16 as i32;
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let Some(press) = geometry(child).and_then(|bar| hit(&bar, y)) else {
                    return false;
                };
                SetCapture(child);
                if GetCapture() != child {
                    return true;
                }
                PRESS.set(Some(press));
                InvalidateRect(child, null(), 0);
                if let Press::Step(code) = press {
                    SetTimer(child, REPEAT, 400, None);
                    layout::on_scroll(window, WM_VSCROLL, code as usize);
                }
            }
            WM_MOUSEMOVE => {
                if let Some(Press::Thumb(grab)) = PRESS.get()
                    && let Some(bar) = geometry(child)
                {
                    drag(window, &bar, y, grab);
                }
            }
            WM_TIMER if wp == REPEAT => {
                if let Some(Press::Step(code)) = PRESS.get()
                    && let Some(bar) = geometry(child)
                {
                    let mut pt = std::mem::zeroed();
                    GetCursorPos(&mut pt);
                    if PtInRect(&bar.rcScrollBar, pt) != 0
                        && hit(&bar, pt.y - bar.rcScrollBar.top) == PRESS.get()
                    {
                        layout::on_scroll(window, WM_VSCROLL, code as usize);
                    }
                    SetTimer(child, REPEAT, 55, None);
                }
            }
            WM_LBUTTONUP | WM_CANCELMODE | WM_SHOWWINDOW if msg != WM_SHOWWINDOW || wp == 0 => {
                if GetCapture() == child {
                    ReleaseCapture();
                }
                return msg == WM_LBUTTONUP;
            }
            WM_CAPTURECHANGED => {
                KillTimer(child, REPEAT);
                PRESS.set(None);
                InvalidateRect(child, null(), 0);
            }
            WM_MOUSELEAVE => {}
            _ => return false,
        }
        true
    }
}
