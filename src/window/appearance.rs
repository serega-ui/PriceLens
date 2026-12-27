use super::*;
use std::{cell::Cell, time::Instant};
use windows_sys::Win32::System::Registry::*;

pub(super) mod paint;
mod scrollbar;
pub(super) use paint::list_item;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub bg: u32,
    pub card: u32,
    pub field: u32,
    pub text: u32,
    pub muted: u32,
    pub line: u32,
    pub hover: u32,
    pub accent: u32,
    pub error: u32,
}
// Win32 COLORREF stores the red channel in the low byte.
const DARK: Palette = Palette {
    bg: 0x262120,
    card: 0x322d2c,
    field: 0x3e3837,
    text: 0xfaf7f6,
    muted: 0xc8bfbb,
    line: 0x423e3d,
    hover: 0x35312f,
    accent: 0xffcd72,
    error: 0x83beff,
};
const LIGHT: Palette = Palette {
    bg: 0xf8f4f2,
    card: 0xffffff,
    field: 0xfcfbfa,
    text: 0x271d16,
    muted: 0x665951,
    line: 0xdddddd,
    hover: 0xe7e4e2,
    accent: 0x9c6800,
    error: 0x003ca1,
};
thread_local! {
 static LIGHTNESS:Cell<u32>=const{Cell::new(0)};
 static MOTION:Cell<Motion>=Cell::new(Motion::default());
 #[cfg(test)]
 pub(super) static WINDOWS:Cell<Option<(bool,bool)>>=const{Cell::new(None)};
}
pub(super) fn palette() -> Palette {
    let t = LIGHTNESS.get();
    Palette {
        bg: mix(DARK.bg, LIGHT.bg, t),
        card: mix(DARK.card, LIGHT.card, t),
        line: mix(DARK.line, LIGHT.line, t),
        hover: mix(DARK.hover, LIGHT.hover, t),
        muted: mix(DARK.muted, LIGHT.muted, t),
        field: mix(DARK.field, LIGHT.field, t),
        text: mix(DARK.text, LIGHT.text, t),
        accent: mix(DARK.accent, LIGHT.accent, t),
        error: mix(DARK.error, LIGHT.error, t),
    }
}

pub(super) const TIMER: usize = 2;
const DURATION: u32 = 160;
fn mix(a: u32, b: u32, t: u32) -> u32 {
    let channel = |shift: u32| {
        ((((a >> shift) & 255) * (DURATION - t) + ((b >> shift) & 255) * t) / DURATION) << shift
    };
    channel(0) | channel(8) | channel(16)
}

#[derive(Clone, Copy, Default)]
struct Motion {
    theme: Option<(Instant, u32, u32)>,
    page: Option<Instant>,
    card: Option<Instant>,
    hover: Option<(Instant, i32)>,
    pressed: Option<(Instant, i32)>,
    leaving: Option<(Instant, i32)>,
}
fn progress(start: Instant) -> u32 {
    start.elapsed().as_millis().min(DURATION as u128) as u32
}

fn enabled(window: HWND) -> bool {
    unsafe {
        if IsWindowVisible(window) == 0 || IsIconic(window) != 0 {
            return false;
        }
        #[cfg(test)]
        if let Some((_, animate)) = WINDOWS.get() {
            return animate;
        }
        let mut value = 0i32;
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut value as *mut i32).cast(),
            0,
        ) != 0
            && value != 0
    }
}

fn start(window: HWND, change: impl FnOnce(&mut Motion)) {
    if enabled(window) && unsafe { SetTimer(window, TIMER, 16, None) } != 0 {
        let mut m = MOTION.get();
        change(&mut m);
        MOTION.set(m);
    }
}

pub(super) fn page(window: HWND) {
    start(window, |m| m.page = Some(Instant::now()));
}
pub(super) fn card(window: HWND) {
    start(window, |m| m.card = Some(Instant::now()));
}

pub(super) fn fade(id: i32, bg: u32, fg: u32) -> u32 {
    let m = MOTION.get();
    match id {
        help::CARD => m.card.map_or(fg, |time| mix(bg, fg, progress(time))),
        RECOGNITION_STATUS | STATUS | RATE_STATUS | SAVE | DISCARD | DRAFT => fg,
        _ if is_section(id) => fg,
        // Keep the new page readable even if another click restarts the transition.
        _ => m
            .page
            .map_or(fg, |time| mix(fg, bg, (DURATION - progress(time)) / 4)),
    }
}

pub(super) fn stop(window: HWND) {
    unsafe {
        KillTimer(window, TIMER);
    }
    if let Some((_, _, to)) = MOTION.take().theme {
        LIGHTNESS.set(to)
    }
}

pub(super) fn tick(window: HWND) {
    let mut m = MOTION.get();
    let full = m.theme.is_some();
    if let Some((time, from, to)) = m.theme {
        let t = progress(time);
        LIGHTNESS.set((from * (DURATION - t) + to * t) / DURATION);
        if t == DURATION {
            m.theme = None
        }
    }
    unsafe {
        if full {
            RedrawWindow(
                window,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
            );
        } else if m.page.is_some() {
            layout::redraw_page(window);
        }
        let mut running = m.theme.is_some();
        for time in [&mut m.page, &mut m.card] {
            if time.is_some_and(|t| progress(t) == DURATION) {
                *time = None
            }
            running |= time.is_some();
        }
        if !full && IsWindowVisible(GetDlgItem(window, help::CARD)) != 0 {
            InvalidateRect(GetDlgItem(window, help::CARD), null(), 1);
        }
        for entry in [&mut m.hover, &mut m.pressed, &mut m.leaving] {
            if let Some((time, id)) = *entry {
                InvalidateRect(GetDlgItem(window, id), null(), 0);
                if progress(time) < DURATION {
                    running = true
                }
            }
        }
        for entry in [&mut m.pressed, &mut m.leaving] {
            if entry.is_some_and(|(time, _)| progress(time) == DURATION) {
                *entry = None
            }
        }
        MOTION.set(m);
        if !running {
            KillTimer(window, TIMER);
        }
    }
}

fn system_light() -> bool {
    #[cfg(test)]
    if let Some((light, _)) = WINDOWS.get() {
        return light;
    }
    let mut value = 0u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut 4,
        ) == 0
            && value != 0
    }
}

pub(super) fn refresh(window: HWND) {
    let light = match window_theme(window) {
        WindowTheme::Light => true,
        WindowTheme::Dark => false,
        WindowTheme::System => system_light(),
    };
    if !enabled(window) {
        stop(window);
    }
    let to = if light { DURATION } else { 0 };
    let from = LIGHTNESS.get();
    if from != to || MOTION.get().theme.is_some() {
        LIGHTNESS.set(to);
        start(window, |m| {
            LIGHTNESS.set(from);
            m.theme = Some((Instant::now(), from, to));
        });
    }
    unsafe {
        let dark = (!light) as i32;
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            4,
        );
        let caption = if light { LIGHT } else { DARK };
        for (attr, color) in [
            (DWMWA_CAPTION_COLOR, caption.bg),
            (DWMWA_TEXT_COLOR, caption.text),
        ] {
            DwmSetWindowAttribute(window, attr as u32, (&color as *const u32).cast(), 4);
        }
        RedrawWindow(
            window,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
        );
    }
}

use windows_sys::Win32::UI::{
    Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE},
    Input::KeyboardAndMouse::*,
    Shell::{DefSubclassProc, SetWindowSubclass},
};
pub(super) fn install(window: HWND) {
    unsafe {
        let mut child = GetWindow(window, GW_CHILD);
        while !child.is_null() {
            let mut name = [0u16; 16];
            let n = GetClassNameW(child, name.as_mut_ptr(), 16);
            let button =
                String::from_utf16_lossy(&name[..n as usize]).eq_ignore_ascii_case("button");
            SetWindowSubclass(child, Some(control), 1, button as usize);
            child = GetWindow(child, GW_HWNDNEXT);
        }
    }
}

fn child_bounds(child: HWND) -> RECT {
    unsafe {
        let mut r = std::mem::zeroed();
        GetWindowRect(child, &mut r);
        MapWindowPoints(
            null_mut(),
            GetParent(child),
            (&mut r as *mut RECT).cast(),
            2,
        );
        r
    }
}

fn invalidate_parent(child: HWND) {
    unsafe {
        let window = GetParent(child);
        let mut r = child_bounds(child);
        if !matches!(GetDlgCtrlID(child), SAVE | DISCARD) {
            r.bottom = r.bottom.min(layout::workspace(window).0.bottom);
        }
        if r.top < r.bottom {
            InvalidateRect(window, &r, 0);
        }
    }
}

unsafe extern "system" fn control(
    child: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _: usize,
    button: usize,
) -> isize {
    unsafe {
        let id = GetDlgCtrlID(child);
        let question = help::is_button(id);
        let button = button != 0;
        let window = GetParent(child);
        if matches!(
            msg,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        ) {
            let close_only = id == help::CARD || help::open_for(window, child);
            help::dismiss(window);
            // The blank parts of cards and labels are separate static windows.
            if !matches!(id, SCROLL | help::CARD)
                && GetWindowLongW(child, GWL_STYLE) as u32 & WS_TABSTOP == 0
            {
                SetFocus(window);
            }
            if close_only {
                // Don't let the same click reopen the help via BN_CLICKED or a pending hover.
                if question {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_CANCEL | TME_HOVER,
                        hwndTrack: child,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                }
                return 0;
            }
        }
        // The native trackbar paints its entire themed surface in WM_PAINT.
        // Its separate erase pass exposes COLOR_BTNFACE before that paint.
        if matches!(id, FONT | TRANSPARENCY) && msg == WM_ERASEBKGND {
            return 1;
        }
        if matches!(id, PREVIEW | FRAGMENT | FONT | TRANSPARENCY) {
            return DefSubclassProc(child, msg, wp, lp);
        }
        match msg {
            WM_NCHITTEST if id == help::CARD => return HTCLIENT as isize,
            WM_NCCALCSIZE if paint::edit(id) => {
                let r = &mut *(lp as *mut RECT);
                paint::inset_edit(child, r);
                return 0;
            }
            WM_NCHITTEST if paint::edit(id) => return HTCLIENT as isize,
            WM_NCPAINT if paint::edit(id) => {
                paint::edit_border(child);
                return 0;
            }
            // A native static would draw the text immediately while the
            // previous page is still visible. We paint these labels ourselves.
            WM_SETTEXT if !button && !paint::edit(id) && !is_combo(id) && id != SCROLL => {
                let result = DefWindowProcW(child, msg, wp, lp);
                InvalidateRect(child, null(), 0);
                return result;
            }
            WM_PAINT | WM_PRINTCLIENT if !paint::edit(id) => {
                let mut paint = std::mem::zeroed();
                let dc = if msg == WM_PAINT {
                    BeginPaint(child, &mut paint)
                } else {
                    wp as HDC
                };
                if id == SCROLL {
                    paint::scrollbar(child, dc);
                } else {
                    paint::draw(child, dc, id, button);
                }
                if msg == WM_PAINT {
                    EndPaint(child, &paint);
                }
                return 0;
            }
            WM_ERASEBKGND if !paint::edit(id) => return 1,
            WM_MOUSEMOVE
                if (button || is_combo(id) || id == SCROLL)
                    && MOTION.get().hover.is_none_or(|(_, hot)| hot != id) =>
            {
                start(window, |m| m.hover = Some((Instant::now(), id)));
                if MOTION.get().hover.is_none() {
                    let mut m = MOTION.get();
                    m.hover = Some((
                        Instant::now() - std::time::Duration::from_millis(DURATION.into()),
                        id,
                    ));
                    MOTION.set(m);
                }
                InvalidateRect(child, null(), 0);
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | if question { TME_HOVER } else { 0 },
                    hwndTrack: child,
                    dwHoverTime: 400,
                };
                TrackMouseEvent(&mut track);
            }
            WM_SETFOCUS | WM_MOUSEHOVER if question => help::show(child),
            WM_KILLFOCUS if shortcuts::rows().any(|r| r.key == id) => shortcuts::cancel(window),
            WM_KILLFOCUS if question => help::leave(child),
            WM_MOUSELEAVE => {
                if question && GetFocus() != child {
                    help::leave(child)
                }
                let mut m = MOTION.get();
                if m.hover.is_some_and(|(_, hot)| hot == id) {
                    m.hover = None;
                    MOTION.set(m);
                    start(window, |m| m.leaving = Some((Instant::now(), id)));
                }
                InvalidateRect(child, null(), 0);
            }
            WM_LBUTTONDOWN | BM_CLICK | WM_KEYDOWN
                if button && (msg != WM_KEYDOWN || wp == VK_SPACE as usize) =>
            {
                start(window, |m| m.pressed = Some((Instant::now(), id)));
            }
            _ => {}
        }
        if id == SCROLL && scrollbar::pointer(child, msg, wp, lp) {
            return 0;
        }
        // Standard buttons otherwise paint a system-coloured face directly
        // during state changes, ahead of the themed frame.
        let suppress = button
            && matches!(msg, BM_SETCHECK | BM_SETSTATE | WM_SETFOCUS | WM_KILLFOCUS)
            && IsWindowVisible(child) != 0;
        if suppress {
            DefSubclassProc(child, WM_SETREDRAW, 0, 0);
        }
        let result = DefSubclassProc(child, msg, wp, lp);
        if suppress {
            DefSubclassProc(child, WM_SETREDRAW, 1, 0);
            invalidate_parent(child);
        }
        if matches!(
            msg,
            WM_SETFOCUS
                | WM_KILLFOCUS
                | BM_SETCHECK
                | BM_SETSTATE
                | WM_LBUTTONUP
                | WM_KEYUP
                | WM_ENABLE
                | CB_SETCURSEL
                | CB_SHOWDROPDOWN
                | WM_SETTEXT
        ) {
            InvalidateRect(child, null(), 1);
        }
        if paint::edit(id) && matches!(msg, WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE) {
            paint::edit_border(child);
        }
        result
    }
}
