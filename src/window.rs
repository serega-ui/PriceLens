use crate::{
    settings::{Position, Settings, Tooltip, WindowTheme},
    steam,
};
use pricelens::{Currency, DirectRates, Rate};
use std::ptr::{null, null_mut};
use windows_sys::Win32::UI::Controls::{
    BufferedPaintInit, BufferedPaintUnInit, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, TBM_SETPOS, TBM_SETRANGEMAX, TBM_SETRANGEMIN, TRACKBAR_CLASSW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
mod shortcuts;
use shortcuts::{HOTKEYS, KEY_HELP};
pub use shortcuts::{capture_shortcut, raw_shortcut, report_hotkeys};
mod cpu;
mod layout;
pub use layout::reveal_focus;
pub mod placement;
use layout::{SCROLL, layout};
mod monitor;
pub use monitor::{monitor_request, record_capture, start_capture, take_capture};
mod diagnostics;
pub use diagnostics::{begin_request, clear_request, finish_request};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, SystemServices::SS_CENTER},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const TRAY_CLICK: u32 = WM_APP + 4;
pub const EXIT: u32 = WM_APP + 5;
pub const APPLY: u32 = WM_APP + 2;
pub const RESTORE_TRAY: u32 = WM_APP + 3;
mod appearance;
mod help;
const WINDOW_THEME_LABEL: i32 = 87;
const WINDOW_THEME: i32 = 88;
fn window_theme(window: HWND) -> WindowTheme {
    match unsafe { SendDlgItemMessageW(window, WINDOW_THEME, CB_GETCURSEL, 0, 0) } {
        1 => WindowTheme::Light,
        2 => WindowTheme::System,
        _ => WindowTheme::Dark,
    }
}
const STOP_DIAGNOSTICS: i32 = 82;
const ROTOR: i32 = 80;
const REPOSITORY: i32 = 81;
const PROJECT_URL: &str = "https://github.com/serega-ui/PriceLens";
const RECOGNITION_STATUS: i32 = 10;
const DRAFT: i32 = 97;
const DIALOG_PANEL: i32 = 98;
const GENERAL: i32 = 11;
const STARTUP: i32 = 12;
const DELAY_LABEL: i32 = 13;
const STEAM_GROUP: i32 = 84;
const APP_GROUP: i32 = 90;
const STARTUP_LABEL: i32 = 91;
const RECOGNITION_LABEL: i32 = 92;
const ROWS: [(i32, i32, i32); 4] = [
    (93, RECOGNITION_LABEL, RECOGNITION),
    (94, DELAY_LABEL, DELAY),
    (95, STARTUP_LABEL, STARTUP),
    (96, WINDOW_THEME_LABEL, WINDOW_THEME),
];
const DELAY: i32 = 14;
pub const TOGGLE: u32 = WM_APP + 7;
const RECOGNITION: i32 = 86;
const DISCARD: i32 = 85;
const SAVE: i32 = 15;
const ABOUT: i32 = 16;
const INFO: i32 = 17;
const NOTICE: i32 = 18;
const STATUS: i32 = 19;
const QUESTION: i32 = 20;
const TO_TRAY: i32 = 21;
const QUIT: i32 = 22;
const SAVE_EXIT: i32 = 210;
const DISCARD_EXIT: i32 = 211;
pub const REFRESH: u32 = WM_APP + 6;
const RATES: i32 = 23;
const UPDATE: i32 = 24;
const RATE_STATUS: i32 = 25;
const RUB_KZT: i32 = 26;
const RUB_KZT_EDIT: i32 = 27;
const RUB_KZT_VALUE: i32 = 28;
const USD_KZT: i32 = 29;
const USD_KZT_EDIT: i32 = 30;
const USD_KZT_VALUE: i32 = 31;
const USD_RUB: i32 = 32;
const USD_RUB_EDIT: i32 = 33;
const USD_RUB_VALUE: i32 = 34;
const TOOLTIP: i32 = 35;
const HEADING: i32 = 36;
const FONT_LABEL: i32 = 37;
const FONT: i32 = 38;
const THEME_LABEL: i32 = 39;
const THEME: i32 = 40;
const TRANSPARENCY_LABEL: i32 = 41;
const TRANSPARENCY: i32 = 42;
const POSITION_LABEL: i32 = 43;
const TBM_GETPOS: u32 = WM_USER;
const POSITION: i32 = 44;
const DIRECTIONS: [(i32, Position, windows_sys::core::PCWSTR); 6] = [
    (POSITION, Position::AboveLeft, w!("↖")),
    (200, Position::Above, w!("↑")),
    (201, Position::AboveRight, w!("↗")),
    (202, Position::BelowLeft, w!("↙")),
    (203, Position::Below, w!("↓")),
    (204, Position::BelowRight, w!("↘")),
];
fn direction(id: i32) -> Option<Position> {
    DIRECTIONS
        .into_iter()
        .find(|entry| entry.0 == id)
        .map(|entry| entry.1)
}
const EXAMPLE: i32 = 205;
const CURRENCY: i32 = 206;
const FONT_VALUE: i32 = 207;
const ALPHA_VALUE: i32 = 208;
const RESET_TOOLTIP: i32 = 209;
const PRECISION_LABEL: i32 = 45;
const PRECISION: i32 = 46;
const SAVINGS: i32 = 47;
const PREVIEW: i32 = 48;
const DIAGNOSTICS: i32 = 49;
const GUIDE: i32 = 50;
const FRAGMENT: i32 = 51;
const BOUNDS: i32 = 52;
const DETAILS: i32 = 53;
const RESOURCES: i32 = 54;
const TIMINGS: i32 = 55;
const REGION_GROUP: i32 = 240;
const RESULT_GROUP: i32 = 241;
const PERFORMANCE_GROUP: i32 = 242;

const SECTIONS: [(i32, &str); 6] = [
    (GENERAL, "Основные"),
    (RATES, "Курсы валют"),
    (TOOLTIP, "Подсказка"),
    (HOTKEYS, "Горячие клавиши"),
    (DIAGNOSTICS, "Диагностика"),
    (ABOUT, "О программе"),
];

fn is_section(id: i32) -> bool {
    SECTIONS.iter().any(|entry| entry.0 == id)
}

fn diagnostics_selected(window: HWND) -> bool {
    checked(window, DIAGNOSTICS)
}

pub fn open_settings(window: HWND) {
    if diagnostics_selected(window) {
        toggle_diagnostics(window);
    } else if choosing_close(window) {
        update_page_visibility(window, None);
    }
}

fn start_status_updates(window: HWND) {
    show_status(window, steam::status());
    if diagnostics_selected(window) {
        diagnostics::reset(window);
    }
    unsafe {
        SetTimer(window, 1, 1000, None);
    }
}

pub fn toggle_diagnostics(window: HWND) {
    unsafe {
        if IsWindowVisible(window) == 0 {
            // Steam must remain foreground and the price under the pointer uncovered.
            SetWindowPos(
                window,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            start_status_updates(window);
            if diagnostics_selected(window) {
                return;
            }
        }
        select_section(
            window,
            if diagnostics_selected(window) {
                GENERAL
            } else {
                DIAGNOSTICS
            },
        );
    }
}

const RATE_CARDS: [i32; 3] = [71, 72, 73];
const PAIRS: [(i32, i32, i32, &str); 3] = [
    (RUB_KZT, RUB_KZT_EDIT, RUB_KZT_VALUE, "1 RUB → KZT"),
    (USD_KZT, USD_KZT_EDIT, USD_KZT_VALUE, "1 USD → KZT"),
    (USD_RUB, USD_RUB_EDIT, USD_RUB_VALUE, "1 USD → RUB"),
];

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Close,
    Exit,
    Error,
}

impl Dialog {
    fn current(window: HWND) -> Option<Self> {
        if !layout::visible(window, QUESTION) {
            None
        } else if layout::visible(window, TO_TRAY) {
            Some(Self::Close)
        } else if layout::visible(window, SAVE_EXIT) {
            Some(Self::Exit)
        } else {
            Some(Self::Error)
        }
    }

    fn actions(self) -> &'static [i32] {
        match self {
            Self::Close => &[TO_TRAY, QUIT, IDCANCEL],
            // A second click on Quit must never discard the draft.
            Self::Exit => &[SAVE_EXIT, IDCANCEL, DISCARD_EXIT],
            Self::Error => &[IDCANCEL],
        }
    }

    fn show(self, window: HWND, message: &str) {
        unsafe {
            // Remember the invalid field while the error owns keyboard focus.
            let restore = if self != Self::Error {
                null_mut()
            } else if IsChild(window, GetFocus()) != 0 {
                GetFocus()
            } else {
                GetDlgItem(window, active_section(window))
            };
            SetWindowLongPtrW(
                GetDlgItem(window, QUESTION),
                GWLP_USERDATA,
                restore as isize,
            );
        }
        set_text(window, QUESTION, message);
        let cancel = if self == Self::Error {
            "Вернуться к настройкам"
        } else {
            "Отмена"
        };
        set_text(window, IDCANCEL, cancel);
        update_page_visibility(window, Some(self));
    }
}

fn initial_focus(window: HWND) -> i32 {
    match Dialog::current(window) {
        None => active_section(window),
        Some(Dialog::Close) => TO_TRAY,
        Some(Dialog::Exit | Dialog::Error) => IDCANCEL,
    }
}

pub fn choosing_close(window: HWND) -> bool {
    unsafe { IsWindowVisible(GetDlgItem(window, QUESTION)) != 0 }
}

fn is_tooltip_combo(id: i32) -> bool {
    matches!(id, EXAMPLE | CURRENCY | THEME | PRECISION)
}

fn is_combo(id: i32) -> bool {
    id == WINDOW_THEME || is_tooltip_combo(id)
}

pub fn dropdown_open(child: HWND) -> bool {
    unsafe { is_combo(GetDlgCtrlID(child)) && SendMessageW(child, CB_GETDROPPEDSTATE, 0, 0) != 0 }
}

pub fn is_action_button(child: HWND) -> bool {
    unsafe {
        matches!(
            GetDlgCtrlID(child),
            RECOGNITION | DISCARD | UPDATE | REPOSITORY | STOP_DIAGNOSTICS
        ) || help::is_button(GetDlgCtrlID(child))
            || shortcuts::is_button(GetDlgCtrlID(child))
            || is_section(GetDlgCtrlID(child))
    }
}

// The single settings window on the UI thread keeps raw draft text in its controls.
thread_local! {
    static APPLIED: std::cell::Cell<Option<Settings>> = const { std::cell::Cell::new(None) };
}

fn has_changes(window: HWND) -> bool {
    let Some(settings) = APPLIED.get() else {
        return false;
    };
    window_theme(window) != settings.window_theme
        || checked(window, STARTUP) != settings.autostart
        || input(window, DELAY) != Some(settings.delay_ms.to_string())
        || tooltip(window) != settings.tooltip
        || shortcuts::read() != settings.hotkeys
        || PAIRS
            .into_iter()
            .zip(settings.manual.values())
            .any(|((check, edit, _, _), rate)| {
                checked(window, check) != rate.is_some()
                    || rate.is_some_and(|value| input(window, edit) != Some(value.decimal()))
            })
}

pub fn request_apply(window: HWND) {
    if has_changes(window) || shortcuts::needs_retry() {
        unsafe {
            PostMessageW(window, APPLY, 0, 0);
        }
    }
}

fn update_actions(window: HWND) {
    let draft = has_changes(window) && !choosing_close(window);
    let save = draft || (shortcuts::needs_retry() && !choosing_close(window));
    if save == layout::visible(window, SAVE) && draft == layout::visible(window, DISCARD) {
        return;
    }
    for (id, visible) in [(SAVE, save), (DISCARD, draft)] {
        unsafe {
            if !visible && GetFocus() == GetDlgItem(window, id) && !choosing_close(window) {
                SetFocus(GetDlgItem(window, active_section(window)));
            }
            ShowWindow(
                GetDlgItem(window, id),
                if visible { SW_SHOWNA } else { SW_HIDE },
            );
        }
    }
    layout::reflow(window, layout::scroll(window).nPos);
}

fn active_section(window: HWND) -> i32 {
    SECTIONS
        .iter()
        .find(|entry| checked(window, entry.0))
        .map_or(GENERAL, |entry| entry.0)
}

fn select_section(window: HWND, section: i32) {
    let was_diagnosing = diagnostics_selected(window);
    for (id, title) in SECTIONS {
        if checked(window, id) != (id == section) {
            unsafe {
                SendDlgItemMessageW(window, id, BM_SETCHECK, (id == section) as usize, 0);
            }
        }
        if id == section {
            set_text(window, HEADING, title);
        }
    }
    if was_diagnosing != diagnostics_selected(window) {
        diagnostics::reset(window);
    }
    update_page_visibility(window, None);
}

pub fn request_exit(window: HWND) -> bool {
    if !has_changes(window) {
        return true;
    }
    crate::open_command(window, crate::Action::Open, false);
    Dialog::Exit.show(window, "Сохранить изменения перед выходом?");
    false
}

pub fn handle_exit(
    window: HWND,
    choice: usize,
    dir: &std::path::Path,
    keys: Option<&mut crate::hotkeys::Hotkeys>,
) -> bool {
    match (Dialog::current(window), choice as i32) {
        (Some(Dialog::Close), QUIT) => request_exit(window),
        (Some(Dialog::Exit), DISCARD_EXIT) => true,
        (Some(Dialog::Exit), SAVE_EXIT) => match apply(window, dir, keys) {
            Ok(_) => true,
            Err(reason) => {
                show_error(window, &reason);
                false
            }
        },
        _ => false,
    }
}

pub fn show_error(window: HWND, reason: &str) {
    Dialog::Error.show(window, reason);
    unsafe {
        SetFocus(GetDlgItem(window, IDCANCEL));
    }
}

fn update_page_visibility(window: HWND, dialog: Option<Dialog>) {
    unsafe {
        let closing = dialog.is_some();
        let show = |id, visible| {
            if layout::visible(window, id) != visible {
                SetWindowPos(
                    GetDlgItem(window, id),
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_NOZORDER
                        | SWP_NOACTIVATE
                        | SWP_NOREDRAW
                        | if visible {
                            SWP_SHOWWINDOW
                        } else {
                            SWP_HIDEWINDOW
                        },
                );
            }
        };
        let active = |id| !closing && checked(window, id);
        for (id, _) in SECTIONS {
            show(id, !closing);
        }

        show(HEADING, !closing);
        show(DIALOG_PANEL, closing);
        for id in [STEAM_GROUP, APP_GROUP].into_iter().chain(
            ROWS.into_iter()
                .flat_map(|(card, label, field)| [card, label, field]),
        ) {
            show(id, active(GENERAL));
        }
        for id in [UPDATE, NOTICE].into_iter().chain(RATE_CARDS) {
            show(id, active(RATES));
        }
        for (check, edit, value, _) in PAIRS {
            show(value, active(RATES));
            show(check, active(RATES));
            sync_rate_input(window, check, edit);
        }
        for id in (FONT_LABEL..=PREVIEW).chain(200..=RESET_TOOLTIP) {
            show(id, active(TOOLTIP));
        }
        shortcuts::show(window, active(HOTKEYS));
        for id in (GUIDE..=TIMINGS).chain([
            REGION_GROUP,
            RESULT_GROUP,
            PERFORMANCE_GROUP,
            STOP_DIAGNOSTICS,
        ]) {
            show(id, active(DIAGNOSTICS));
        }
        for id in [ROTOR, INFO, REPOSITORY] {
            show(id, active(ABOUT));
        }
        show(QUESTION, closing);
        let actions = dialog.map_or(&[][..], Dialog::actions);
        for id in [TO_TRAY, QUIT, SAVE_EXIT, IDCANCEL, DISCARD_EXIT] {
            show(id, actions.contains(&id));
        }
        appearance::page(window);
        help::dismiss(window);
        for (field, _) in help::topics() {
            show(
                help::button(field),
                GetWindowLongW(GetDlgItem(window, field), GWL_STYLE) as u32 & WS_VISIBLE != 0,
            );
        }
        update_actions(window);
        layout(window, 0);
        if IsWindowVisible(window) != 0 && GetForegroundWindow() == window {
            SetFocus(GetDlgItem(window, initial_focus(window)));
        }
    }
}

fn taskbar_created() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

unsafe extern "system" fn window_proc(window: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_CREATE => {
                BufferedPaintInit();
                taskbar_created();
            }
            WM_NCDESTROY => {
                BufferedPaintUnInit();
                return DefWindowProcW(window, msg, wp, lp);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                help::dismiss(window);
                SetFocus(window);
                return DefWindowProcW(window, msg, wp, lp);
            }
            WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN | WM_NCXBUTTONDOWN => {
                help::dismiss(window);
                return DefWindowProcW(window, msg, wp, lp);
            }
            crate::tray::CALLBACK if matches!(lp as u32, WM_LBUTTONUP | WM_RBUTTONUP) => {
                PostMessageW(window, TRAY_CLICK, wp, lp);
            }
            WM_KEYDOWN if wp == 9 => {
                let target = GetDlgItem(window, initial_focus(window));
                if IsWindowVisible(target) != 0 {
                    SetFocus(target);
                }
            }
            WM_CLOSE => {
                if diagnostics_selected(window) {
                    diagnostics::stop(window);
                }
                Dialog::Close.show(window, "Закрыть PriceLens или свернуть в трей?");
            }
            WM_COMMAND if wp & 0xffff == IDCANCEL as usize && choosing_close(window) => {
                if diagnostics_selected(window) {
                    diagnostics::reset(window);
                }
                let restore =
                    SetWindowLongPtrW(GetDlgItem(window, QUESTION), GWLP_USERDATA, 0) as HWND;
                update_page_visibility(window, None);
                if IsChild(window, restore) != 0 && IsWindowVisible(restore) != 0 {
                    SetFocus(restore);
                    reveal_focus(window);
                }
            }
            WM_COMMAND if wp == TO_TRAY as usize => {
                ShowWindow(window, SW_HIDE);
            }
            WM_COMMAND if matches!(wp as i32, QUIT | SAVE_EXIT | DISCARD_EXIT) => {
                PostMessageW(window, EXIT, wp, 0);
            }
            WM_COMMAND if wp >> 16 == 0 && is_section(wp as i32) => {
                select_section(window, wp as i32);
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                if msg == WM_SETTINGCHANGE {
                    PostMessageW(window, RESTORE_TRAY, 0, 0);
                }
                appearance::refresh(window);
                return DefWindowProcW(window, msg, wp, lp);
            }
            WM_COMMAND if wp == WINDOW_THEME as usize | ((CBN_SELCHANGE as usize) << 16) => {
                appearance::refresh(window);
                update_actions(window);
            }
            WM_DRAWITEM if is_combo(wp as i32) => {
                appearance::list_item(
                    &*(lp as *const windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT),
                );
                return 1;
            }
            WM_DRAWITEM if wp == FRAGMENT as usize => {
                diagnostics::draw(
                    &*(lp as *const windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT),
                );
                return 1;
            }
            WM_COMMAND if shortcuts::is_button(wp as i32) => shortcuts::click(window, wp as i32),
            WM_HSCROLL if lp != 0 && matches!(GetDlgCtrlID(lp as HWND), FONT | TRANSPARENCY) => {
                update_slider_labels(window);
                update_preview(window);
            }
            WM_COMMAND if wp as i32 == RESET_TOOLTIP => {
                populate_tooltip(window, Tooltip::default());
                update_actions(window);
            }
            WM_COMMAND
                if direction(wp as i32).is_some()
                    || wp == SAVINGS as usize
                    || wp >> 16 == CBN_SELCHANGE as usize
                        && is_tooltip_combo(wp as i32 & 0xffff) =>
            {
                if let Some(position) = direction(wp as i32) {
                    select_direction(window, position);
                }
                update_preview(window);
            }
            WM_DRAWITEM if wp == PREVIEW as usize => {
                let item = &*(lp as *const windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT);
                // The owner-drawn static can repaint past its window region on a
                // partial update. Keep the full preview size for positioning.
                let saved = SaveDC(item.hDC);
                let mut clip = std::mem::zeroed();
                if GetWindowRgnBox(item.hwndItem, &mut clip) != 0 {
                    IntersectClipRect(item.hDC, clip.left, clip.top, clip.right, clip.bottom);
                }
                SetDCBrushColor(item.hDC, appearance::palette().field);
                SetTextColor(item.hDC, appearance::palette().text);
                SetBkMode(item.hDC, TRANSPARENT as i32);
                FillRect(item.hDC, &item.rcItem, GetStockObject(DC_BRUSH));
                let style = tooltip(window);
                let currency = match SendDlgItemMessageW(window, CURRENCY, CB_GETCURSEL, 0, 0) {
                    1 => Currency::RUB,
                    2 => Currency::USD,
                    _ => Currency::KZT,
                };
                let discount = SendDlgItemMessageW(window, EXAMPLE, CB_GETCURSEL, 0, 0) == 1;
                if crate::overlay::preview(
                    item.hDC,
                    item.rcItem.right,
                    item.rcItem.bottom,
                    layout::scale(window) as u32,
                    style,
                    &crate::tooltip::preview(style, currency, discount),
                )
                .is_err()
                {
                    let mut msg: Vec<_> = "Не удалось показать пример".encode_utf16().collect();
                    DrawTextW(
                        item.hDC,
                        msg.as_mut_ptr(),
                        msg.len() as i32,
                        &mut item.rcItem.clone(),
                        DT_CENTER,
                    );
                }
                RestoreDC(item.hDC, saved);
                return 1;
            }
            WM_COMMAND if wp == STOP_DIAGNOSTICS as usize => {
                select_section(window, GENERAL);
            }
            WM_COMMAND if wp == REPOSITORY as usize => {
                let url: Vec<_> = PROJECT_URL.encode_utf16().chain([0]).collect();
                if windows_sys::Win32::UI::Shell::ShellExecuteW(
                    window,
                    w!("open"),
                    url.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                ) as usize
                    <= 32
                {
                    show_error(window, "Не удалось открыть ссылку в браузере.");
                }
            }
            WM_COMMAND if help::is_button(wp as i32) => help::show(lp as HWND),
            WM_COMMAND if wp == RECOGNITION as usize => {
                PostMessageW(window, TOGGLE, 0, 0);
            }
            WM_COMMAND if wp == DISCARD as usize => {
                if let Some(settings) = APPLIED.get() {
                    populate(window, settings);
                }
            }
            WM_COMMAND if wp == SAVE as usize => {
                request_apply(window);
            }
            WM_COMMAND if wp == UPDATE as usize => {
                PostMessageW(window, REFRESH, 0, 0);
            }
            WM_COMMAND
                if wp == STARTUP as usize
                    || wp >> 16 == EN_CHANGE as usize && APPLIED.get().is_some() =>
            {
                update_actions(window);
            }
            WM_SHOWWINDOW => {
                if wp != 0 {
                    start_status_updates(window);
                } else {
                    KillTimer(window, 1);
                    if diagnostics_selected(window) {
                        diagnostics::stop(window);
                    }
                    update_page_visibility(window, None);
                    appearance::stop(window);
                }
                return DefWindowProcW(window, msg, wp, lp);
            }
            WM_COMMAND => {
                if let Some(&(check, edit, _, _)) = PAIRS.iter().find(|p| p.0 as usize == wp) {
                    sync_rate_input(window, check, edit);
                    update_actions(window);
                }
            }
            WM_TIMER if wp == appearance::TIMER => appearance::tick(window),
            WM_SIZE if wp == SIZE_MINIMIZED as usize => {
                appearance::stop(window);
                help::dismiss(window);
            }
            WM_TIMER if wp == 1 => {
                show_status(window, steam::status());
                monitor::sample(window);
            }
            WM_ENDSESSION if wp != 0 => {
                if crate::Launch::from_args(std::env::args_os().skip(1))
                    != crate::Launch::CheckRates
                {
                    placement::save(window, &crate::settings::directory());
                }
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lp as *mut MINMAXINFO);
                info.ptMinTrackSize = layout::minimum(window);
            }
            WM_MOVING => {
                layout::on_geometry(window, msg, Some(&mut *(lp as *mut RECT)));
                return 1;
            }
            WM_SIZE | WM_MOVE | WM_DPICHANGED if IsIconic(window) == 0 => {
                if !GetDlgItem(window, IDCANCEL).is_null() {
                    layout::on_geometry(window, msg, None);
                }
            }
            WM_MOUSEWHEEL | WM_VSCROLL => layout::on_scroll(window, msg, wp),
            WM_ERASEBKGND => return 1,
            WM_PAINT => appearance::paint::frame(window),
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT => {
                let dc = wp as HDC;
                let id = GetDlgCtrlID(lp as HWND);
                let p = appearance::palette();
                let bg = if matches!(msg, WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT)
                    || appearance::paint::edit(id)
                {
                    p.field
                } else {
                    p.bg
                };
                SetTextColor(dc, p.text);
                SetBkColor(dc, bg);
                SetDCBrushColor(dc, bg);
                return GetStockObject(DC_BRUSH) as isize;
            }
            WM_DESTROY => {
                appearance::stop(window);
                replace_rotor(window, null_mut());
                replace_window_icon(window, ICON_SMALL, null_mut());
                replace_window_icon(window, ICON_BIG, null_mut());
                monitor::stop();
                diagnostics::forget();
                release_fonts(current_fonts(window));
            }
            WM_DISPLAYCHANGE => {
                PostMessageW(window, RESTORE_TRAY, 0, 0);
                return DefWindowProcW(window, msg, wp, lp);
            }
            _ if msg >= 0xc000 && msg == taskbar_created() => {
                PostMessageW(window, RESTORE_TRAY, 0, 0);
            }
            _ => return DefWindowProcW(window, msg, wp, lp),
        }
        0
    }
}

fn label(child: HWND) -> Vec<u16> {
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(child) as usize + 1];
        let n = GetWindowTextW(child, buf.as_mut_ptr(), buf.len() as i32);
        buf.truncate(n as usize);
        buf
    }
}

fn set_text(window: HWND, id: i32, text: &str) {
    let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
    unsafe {
        SetDlgItemTextW(window, id, wide.as_ptr());
    }
}

fn status_item(window: HWND, id: i32, text: &str, warning: bool) {
    unsafe {
        let child = GetDlgItem(window, id);
        let mut old = [0; 128];
        let n = GetWindowTextW(child, old.as_mut_ptr(), 128);
        let changed = SetWindowLongPtrW(child, GWLP_USERDATA, warning as isize) != warning as isize;
        if changed || !text.encode_utf16().eq(old[..n as usize].iter().copied()) {
            set_text(window, id, text);
            layout::reflow(window, layout::scroll(window).nPos);
            layout::redraw_statuses(window);
        }
    }
}

fn show_status(window: HWND, steam_status: steam::Status) {
    let paused = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) != 0 };
    status_item(
        window,
        STATUS,
        match steam_status {
            steam::Status::Running => "Steam запущен",
            steam::Status::Stopped => "Steam не запущен",
            steam::Status::Unknown => "Не удалось проверить состояние Steam",
        },
        steam_status != steam::Status::Running,
    );
    status_item(
        window,
        RECOGNITION_STATUS,
        if paused {
            "Распознавание на паузе"
        } else {
            "Распознавание включено"
        },
        paused,
    );
}

pub fn set_recognition(window: HWND, enabled: bool) {
    unsafe {
        set_text(
            window,
            RECOGNITION,
            if enabled {
                "Приостановить"
            } else {
                "Возобновить"
            },
        );
        SetWindowLongPtrW(window, GWLP_USERDATA, (!enabled) as isize);
        if IsWindowVisible(window) != 0 {
            show_status(window, steam::status());
        }
    }
}

fn update_preview(window: HWND) {
    update_actions(window);
    unsafe {
        InvalidateRect(GetDlgItem(window, PREVIEW), null(), 0);
    }
}

fn select_direction(window: HWND, selected: Position) {
    for (id, position, _) in DIRECTIONS {
        unsafe {
            SendDlgItemMessageW(window, id, BM_SETCHECK, (position == selected) as usize, 0);
        }
    }
}

fn update_slider_labels(window: HWND) {
    let style = tooltip(window);
    set_text(window, FONT_VALUE, &style.font.to_string());
    set_text(window, ALPHA_VALUE, &format!("{} %", style.transparency));
}

fn populate_tooltip(window: HWND, style: Tooltip) {
    unsafe {
        let levels = Tooltip::TRANSPARENCY_PERCENTAGES;
        for (id, min, max, value) in [
            (
                FONT,
                *Tooltip::FONT_SIZES.start(),
                *Tooltip::FONT_SIZES.end(),
                style.font,
            ),
            (
                TRANSPARENCY,
                0,
                levels.len() as u8 - 1,
                levels
                    .iter()
                    .position(|v| *v == style.transparency)
                    .unwrap_or(1) as u8,
            ),
        ] {
            SendDlgItemMessageW(window, id, TBM_SETRANGEMIN, 0, min as isize);
            SendDlgItemMessageW(window, id, TBM_SETRANGEMAX, 0, max as isize);
            SendDlgItemMessageW(window, id, TBM_SETPOS, 0, value as isize);
            InvalidateRect(GetDlgItem(window, id), null(), 0);
        }
        for (id, index) in [
            (THEME, style.light as usize),
            (PRECISION, style.precision as usize),
        ] {
            if SendDlgItemMessageW(window, id, CB_GETCURSEL, 0, 0) != index as isize {
                SendDlgItemMessageW(window, id, CB_SETCURSEL, index, 0);
            }
        }
        select_direction(window, style.position);
        SendDlgItemMessageW(window, SAVINGS, BM_SETCHECK, style.savings as usize, 0);
        update_slider_labels(window);
        InvalidateRect(GetDlgItem(window, PREVIEW), null(), 0);
    }
}

fn tooltip(window: HWND) -> Tooltip {
    let selection =
        |id| unsafe { SendDlgItemMessageW(window, id, CB_GETCURSEL, 0, 0).max(0) as u8 };
    Tooltip {
        font: unsafe { SendDlgItemMessageW(window, FONT, TBM_GETPOS, 0, 0) as u8 },
        light: selection(THEME) == 1,
        transparency: Tooltip::TRANSPARENCY_PERCENTAGES
            [unsafe { SendDlgItemMessageW(window, TRANSPARENCY, TBM_GETPOS, 0, 0) as usize }],
        position: DIRECTIONS
            .into_iter()
            .find(|(id, _, _)| checked(window, *id))
            .map(|(_, position, _)| position)
            .unwrap_or(Tooltip::default().position),
        precision: selection(PRECISION),
        savings: checked(window, SAVINGS),
    }
}

fn sync_rate_input(window: HWND, check: i32, edit: i32) {
    unsafe {
        let manual = checked(window, check);
        let enabled = windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(GetDlgItem(
            window, check,
        )) != 0;
        EnableWindow(GetDlgItem(window, edit), (enabled && manual) as i32);
        let show = manual && layout::visible(window, check);
        ShowWindow(
            GetDlgItem(window, edit),
            if show { SW_SHOWNA } else { SW_HIDE },
        );
    }
}

pub fn populate(window: HWND, settings: Settings) {
    // A new window has no selection (CB_ERR), even if this UI thread
    // previously hosted another window with a different palette.
    let refresh_theme = unsafe {
        SendDlgItemMessageW(window, WINDOW_THEME, CB_GETCURSEL, 0, 0)
            != settings.window_theme as isize
    };
    unsafe {
        APPLIED.set(None);
        shortcuts::populate(window, settings.hotkeys);
        populate_tooltip(window, settings.tooltip);
        if refresh_theme {
            SendDlgItemMessageW(
                window,
                WINDOW_THEME,
                CB_SETCURSEL,
                settings.window_theme as usize,
                0,
            );
        }
        SendDlgItemMessageW(window, STARTUP, BM_SETCHECK, settings.autostart as usize, 0);
    }
    set_text(window, DELAY, &settings.delay_ms.to_string());
    for ((check, edit, _, _), rate) in PAIRS.into_iter().zip(settings.manual.values()) {
        unsafe {
            SendDlgItemMessageW(window, check, BM_SETCHECK, rate.is_some() as usize, 0);
            sync_rate_input(window, check, edit);
        }
        set_text(window, edit, &rate.map(Rate::decimal).unwrap_or_default());
    }
    APPLIED.set(Some(settings));
    if refresh_theme {
        appearance::refresh(window);
    }
    update_actions(window);
}

pub fn show_rates(window: HWND, official: &crate::rates::Status) -> crate::rates::Status {
    let status = official.effective(APPLIED.get().map(|s| s.manual).unwrap_or_default());
    let available = status.rates.values().into_iter().flatten().count();
    let message = match status.updated {
        _ if status.control => format!("Контрольные курсы {available}/3"),
        _ if status.suggest_manual => "Курсы 0/3 · введите вручную".into(),
        None => format!("Курсы {available}/3 · обновление…"),
        Some(0) => format!("Курсы {available}/3 · сбой обновления"),
        Some(3) => format!("Курсы {available}/3"),
        Some(count) => format!("Курсы {available}/3 · обновлено {count}/3"),
    };
    let loading = !status.control && status.updated.is_none();
    set_text(
        window,
        UPDATE,
        if loading {
            "Обновление…"
        } else {
            "Обновить курсы"
        },
    );
    unsafe {
        EnableWindow(
            GetDlgItem(window, UPDATE),
            (!loading && !status.control) as i32,
        );
    }
    if status.control {
        unsafe {
            for (check, edit, _, _) in PAIRS {
                EnableWindow(GetDlgItem(window, check), 0);
                EnableWindow(GetDlgItem(window, edit), 0);
            }
        }
    }
    for ((_, _, value, direction), row) in PAIRS.into_iter().zip(official.bank_rows()) {
        set_text(window, value, &format!("{direction}\r\n{row}"));
    }
    if checked(window, RATES) {
        layout::reflow(window, layout::scroll(window).nPos);
    }
    status_item(
        window,
        RATE_STATUS,
        &message,
        available < 3 || (!status.control && matches!(status.updated, Some(0..=2))),
    );
    status
}

fn checked(window: HWND, id: i32) -> bool {
    unsafe { SendDlgItemMessageW(window, id, BM_GETCHECK, 0, 0) == 1 }
}

fn input(window: HWND, id: i32) -> Option<String> {
    unsafe {
        let mut text = [0u16; 32];
        let count = GetDlgItemTextW(window, id, text.as_mut_ptr(), text.len() as i32) as usize;
        (count < text.len() - 1).then(|| String::from_utf16_lossy(&text[..count]))
    }
}

fn invalid(window: HWND, page: i32, field: i32, reason: String) -> String {
    select_section(window, page);
    unsafe {
        if IsWindowVisible(window) != 0 {
            SetFocus(GetDlgItem(window, field));
            reveal_focus(window);
        }
    }
    reason
}

pub fn apply(
    window: HWND,
    dir: &std::path::Path,
    mut keys: Option<&mut crate::hotkeys::Hotkeys>,
) -> Result<Settings, String> {
    let previous = APPLIED.get().ok_or("Настройки ещё не загружены.")?;
    let next = read(window)?;
    if let Some(keys) = keys.as_mut() {
        if let Err(errors) = keys.try_apply(next.hotkeys) {
            return Err(shortcuts::conflict(window, &errors));
        }
    } else {
        // Control mode validates duplicates without registering global hotkeys.
        for (i, row) in shortcuts::rows().enumerate() {
            if let Some(reason) = crate::hotkeys::duplicate(&next.hotkeys, i) {
                return Err(invalid(window, HOTKEYS, row.key, reason.to_string()));
            }
        }
    }
    if next.apply(previous, dir).is_err() {
        let mut reason = String::from("Не удалось сохранить настройки. Проверьте права доступа.");
        if let Some(keys) = keys {
            let errors = keys.apply(previous.hotkeys);
            if !errors.is_empty() {
                reason.push_str("\r\nНе удалось восстановить сочетания.\r\n");
                reason.push_str(&shortcuts::conflict(window, &errors));
            }
        }
        return Err(reason);
    }
    shortcuts::clear_conflicts();
    populate(window, next);
    Ok(next)
}

fn read(window: HWND) -> Result<Settings, String> {
    let delay_ms = input(window, DELAY)
        .and_then(|v| Settings::parse_delay(&v))
        .ok_or_else(|| {
            invalid(
                window,
                GENERAL,
                DELAY,
                "Введите задержку от 1 до 60 000 мс.".into(),
            )
        })?;
    let mut manual = [None; 3];
    for ((check, edit, _, direction), rate) in PAIRS.into_iter().zip(&mut manual) {
        if checked(window, check) {
            *rate = Some(input(window, edit).and_then(|v| Rate::manual(&v))
                .ok_or_else(|| invalid(window, RATES, edit, format!("{direction} — введите положительный курс, например 5,25 (до 9 знаков после запятой).")))?);
        }
    }
    Ok(Settings {
        hotkeys: shortcuts::read(),
        window_theme: window_theme(window),
        tooltip: tooltip(window),
        autostart: checked(window, STARTUP),
        delay_ms,
        manual: DirectRates::from_values(manual),
    })
}

// The parent paints through the children in one buffered pass.
const STYLE: u32 = WS_OVERLAPPEDWINDOW;

fn current_fonts(window: HWND) -> [isize; 6] {
    unsafe {
        [STATUS, HEADING, INFO, STEAM_GROUP, DELAY_LABEL, QUESTION]
            .map(|id| SendDlgItemMessageW(window, id, WM_GETFONT, 0, 0))
    }
}

fn release_fonts(fonts: [isize; 6]) {
    for font in fonts {
        if font != 0 {
            unsafe {
                DeleteObject(font as HFONT);
            }
        }
    }
}

fn replace_window_icon(window: HWND, kind: u32, icon: HICON) {
    unsafe {
        let old = SendMessageW(window, WM_SETICON, kind as usize, icon as isize);
        if old != 0 {
            DestroyIcon(old as HICON);
        }
    }
}

fn replace_rotor(window: HWND, icon: HICON) {
    unsafe {
        let old = SendDlgItemMessageW(window, ROTOR, STM_SETICON, icon as usize, 0);
        if old != 0 {
            DestroyIcon(old as HICON);
        }
    }
}

pub struct StartingInstance(std::os::windows::io::OwnedHandle);

impl StartingInstance {
    // Release startup waiters but retain the named object for the lifetime of the app.
    pub fn window_ready(self) -> std::os::windows::io::OwnedHandle {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            windows_sys::Win32::System::Threading::ReleaseMutex(self.0.as_raw_handle());
        }
        self.0
    }
}

pub fn single_instance(launch: crate::Launch) -> Option<StartingInstance> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
        System::Threading::{CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject},
    };
    unsafe {
        // Only the creator owns the mutex until the settings window is ready.
        let handle = CreateMutexW(null(), 1, w!("Local\\PriceLens.Instance"));
        if handle.is_null() {
            if launch == crate::Launch::Background {
                return None;
            }
            MessageBoxW(
                null_mut(),
                w!("Не удалось проверить запуск PriceLens."),
                w!("PriceLens"),
                MB_ICONERROR,
            );
            return None;
        }
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let instance = OwnedHandle::from_raw_handle(handle);
        if exists {
            if launch == crate::Launch::Background
                || WaitForSingleObject(handle, INFINITE) != WAIT_OBJECT_0
            {
                return None;
            }
            ReleaseMutex(handle);
            let window = FindWindowW(w!("PriceLensWindow"), null());
            let mut pid = 0;
            if !window.is_null() && GetWindowThreadProcessId(window, &mut pid) != 0 {
                AllowSetForegroundWindow(pid);
                PostMessageW(window, TRAY_CLICK, 0, WM_LBUTTONUP as isize);
            }
            return None;
        }
        Some(StartingInstance(instance))
    }
}

#[cfg(test)]
fn create_window() -> Option<(HWND, HWND)> {
    create_at(None)
}

pub fn create_at(saved: Option<(RECT, bool)>) -> Option<(HWND, HWND)> {
    unsafe {
        if InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        }) == 0
        {
            return None;
        }
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            cbWndExtra: layout::EXTRA_BYTES,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: w!("PriceLensWindow"),
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let (x, y, width, height, style) = match saved {
            Some((r, zoomed)) => (
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                STYLE | if zoomed { WS_MAXIMIZE } else { 0 },
            ),
            None => (CW_USEDEFAULT, CW_USEDEFAULT, 490, 412, STYLE),
        };
        let window = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("PriceLens  │  Настройки"),
            style,
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return None;
        }

        let label = w!("STATIC");
        let band = SS_CENTER | windows_sys::Win32::System::SystemServices::SS_CENTERIMAGE;
        let checkbox = WS_TABSTOP | BS_AUTOCHECKBOX as u32;
        let edit = WS_TABSTOP | ES_AUTOHSCROLL as u32;
        let combo = WS_TABSTOP | (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32;
        let navigation = SECTIONS.into_iter().map(|(id, _)| {
            let style = WS_TABSTOP | (BS_CHECKBOX | BS_PUSHLIKE | BS_LEFT) as u32;
            (id, w!("BUTTON"), w!(""), style)
        });
        for (id, kind, text, style) in navigation.chain([
            (help::CARD,label,w!(""),SS_CENTER),
            (SCROLL, w!("SCROLLBAR"), w!(""), SBS_VERT as u32),
            (RECOGNITION_STATUS,label,w!("Распознавание включено"),band),
            (DRAFT,label,w!("Есть изменения"),0),
            (
                KEY_HELP,
                label,
                w!("Выберите поле и нажмите Ctrl, Alt или Shift (можно вместе) и A–Z, 0–9 или F1–F11. Esc отменяет запись. После применения сочетания действуют во всех приложениях."),
                0,
            ),
            (
                GUIDE,
                label,
                w!(
                    "Переключитесь в Steam, задержите указатель на цене и вернитесь через Alt+Tab.\r\nРамка показывает область цены, метки — положение указателя. Данные только в памяти."
                ),
                0,
            ),
            (
                FRAGMENT,
                label,
                w!(""),
                windows_sys::Win32::System::SystemServices::SS_OWNERDRAW,
            ),
            (REGION_GROUP, label, w!("Область распознавания"), 0),
            (RESULT_GROUP, label, w!("Результат"), 0),
            (PERFORMANCE_GROUP, label, w!("Производительность"), 0),
            (BOUNDS, label, w!(""), 0),
            (RESOURCES, label, w!(""), 0),
            (TIMINGS, label, w!(""), 0),
            (
                DETAILS,
                label,
                w!(""),
                windows_sys::Win32::System::SystemServices::SS_NOPREFIX,
            ),
            (HEADING, label, w!(""), 0),
            (STOP_DIAGNOSTICS, w!("BUTTON"), w!("Выключить диагностику"), WS_TABSTOP),
            (FONT_LABEL, label, w!("Размер шрифта"), 0),
            (FONT, TRACKBAR_CLASSW, w!(""), WS_TABSTOP),
            (THEME_LABEL, label, w!("Тема"), 0),
            (THEME, w!("COMBOBOX"), w!(""), combo),
            (TRANSPARENCY_LABEL, label, w!("Прозрачность"), 0),
            (TRANSPARENCY, TRACKBAR_CLASSW, w!(""), WS_TABSTOP),
            (POSITION_LABEL, label, w!("От указателя"), 0),
        ]).chain(DIRECTIONS.map(|(id,_,arrow)| (id,w!("BUTTON"),arrow,WS_TABSTOP | BS_RADIOBUTTON as u32))).chain([
            (FONT_VALUE,label,w!(""),0),
            (ALPHA_VALUE,label,w!(""),0),
            (PRECISION_LABEL, label, w!("Знаков в дроби"), 0),
            (PRECISION, w!("COMBOBOX"), w!(""), combo),
            (SAVINGS, w!("BUTTON"), w!("Показывать экономию"), checkbox),
            (RESET_TOOLTIP,w!("BUTTON"),w!("Сбросить оформление"),WS_TABSTOP),
            (EXAMPLE,w!("COMBOBOX"),w!(""),combo),
            (CURRENCY,w!("COMBOBOX"),w!(""),combo),
            (
                PREVIEW,
                label,
                w!("Предпросмотр"),
                windows_sys::Win32::System::SystemServices::SS_OWNERDRAW,
            ),
            (STEAM_GROUP,label,w!("Работа со Steam"),0),
            (APP_GROUP,label,w!("Приложение"),0),
            (RECOGNITION_LABEL,label,w!("Распознавание цен"),0),
            (RECOGNITION,w!("BUTTON"),w!("Приостановить"),WS_TABSTOP),
            (DELAY_LABEL,label,w!("Задержка наведения"),0),
            (DELAY,w!("EDIT"),w!(""),WS_TABSTOP | (ES_CENTER|ES_NUMBER|ES_AUTOHSCROLL) as u32),
            (STARTUP_LABEL,label,w!("Запускать при входе в Windows"),0),
            (STARTUP,w!("BUTTON"),w!("Запускать при входе в Windows"),checkbox),
            (WINDOW_THEME_LABEL,label,w!("Тема окна"),0),
            (WINDOW_THEME,w!("COMBOBOX"),w!(""),combo),
            (UPDATE, w!("BUTTON"), w!("Обновить курсы"), WS_TABSTOP),
            (RUB_KZT_VALUE, label, w!(""), 0),
            (RUB_KZT, w!("BUTTON"), w!("Ручной"), checkbox),
            (RUB_KZT_EDIT, w!("EDIT"), w!(""), edit),
            (USD_KZT_VALUE, label, w!(""), 0),
            (USD_KZT, w!("BUTTON"), w!("Ручной"), checkbox),
            (USD_KZT_EDIT, w!("EDIT"), w!(""), edit),
            (USD_RUB_VALUE, label, w!(""), 0),
            (USD_RUB, w!("BUTTON"), w!("Ручной"), checkbox),
            (USD_RUB_EDIT, w!("EDIT"), w!(""), edit),
            (RATE_STATUS, label, w!("Курсы…"), band),
            (
                SAVE,
                w!("BUTTON"),
                w!("Применить"),
                WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            ),
            (DISCARD, w!("BUTTON"), w!("Отменить изменения"), WS_TABSTOP),
            (ROTOR, label, w!(""), windows_sys::Win32::System::SystemServices::SS_ICON),
            (REPOSITORY, w!("BUTTON"), w!(""), WS_TABSTOP),
            (INFO, label, w!(""), 0),
            (NOTICE, label, w!(""), 0),
            (STATUS, label, w!(""), band),
            (
                QUESTION,
                label,
                w!("Закрыть PriceLens или свернуть в трей?"),
                SS_CENTER,
            ),
            (TO_TRAY, w!("BUTTON"), w!("Свернуть в трей"), WS_TABSTOP),
            (QUIT, w!("BUTTON"), w!("Выйти из PriceLens"), WS_TABSTOP),
            (SAVE_EXIT, w!("BUTTON"), w!("Сохранить и выйти"), WS_TABSTOP),
            (IDCANCEL, w!("BUTTON"), w!("Отмена"), WS_TABSTOP),
            (DISCARD_EXIT, w!("BUTTON"), w!("Выйти без сохранения"), WS_TABSTOP),
        ])
        .chain(shortcuts::rows().flat_map(|row| [
            (row.label, label, w!(""), 0),
            (row.key, w!("BUTTON"), w!(""), WS_TABSTOP),
            (row.disable, w!("BUTTON"), w!("Отключить"), WS_TABSTOP),
            (row.reset, w!("BUTTON"), w!("По умолчанию"), WS_TABSTOP),
            (row.warning, label, w!(""), 0),
        ])).chain(help::topics().map(|(field,_)|(help::button(field),w!("BUTTON"),w!("?"),WS_TABSTOP))).chain([(DIALOG_PANEL,label,w!(""),0)]).chain(ROWS.map(|(card,_,_)|(card,label,w!(""),0)))
        .chain(RATE_CARDS.map(|card| (card, label, w!(""), 0))) {
            if CreateWindowExW(
                0,
                kind,
                text,
                WS_CHILD | WS_CLIPSIBLINGS | style | if matches!(id, RECOGNITION_STATUS | STATUS | RATE_STATUS) { WS_VISIBLE } else { 0 },
                0,
                0,
                0,
                0,
                window,
                id as HMENU,
                instance,
                null(),
            )
            .is_null()
            {
                DestroyWindow(window);
                return None;
            }
        }
        for (field, _) in help::topics() {
            SetWindowPos(
                GetDlgItem(window, help::button(field)),
                GetDlgItem(window, field),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        appearance::install(window);
        for (id, values) in [
            (EXAMPLE, vec!["Обычная цена".into(), "Со скидкой".into()]),
            (CURRENCY, vec!["KZT".into(), "RUB".into(), "USD".into()]),
            (
                WINDOW_THEME,
                vec!["Тёмная".into(), "Светлая".into(), "Системная".into()],
            ),
            (THEME, vec!["Тёмная".into(), "Светлая".into()]),
            (
                PRECISION,
                (0..=Tooltip::MAX_PRECISION)
                    .map(|v| v.to_string())
                    .collect(),
            ),
        ] {
            for value in values {
                let wide: Vec<_> = value.encode_utf16().chain([0]).collect();
                SendDlgItemMessageW(window, id, CB_ADDSTRING, 0, wide.as_ptr() as isize);
            }
        }
        SendDlgItemMessageW(window, EXAMPLE, CB_SETCURSEL, 1, 0);
        SendDlgItemMessageW(window, CURRENCY, CB_SETCURSEL, 0, 0);
        for (id, title) in SECTIONS {
            set_text(window, id, title);
        }
        set_text(window, REPOSITORY, PROJECT_URL);
        shortcuts::initialize(window);
        populate(window, Settings::default());
        set_text(
            window,
            INFO,
            concat!(
                "PriceLens ",
                env!("CARGO_PKG_VERSION"),
                "\r\n\r\nПересчёт цен Steam в тенге, рубли и доллары США.\r\n",
                "PriceLens обрабатывает изображения локально на этом компьютере.\r\n\r\n",
                "Источники курсов — Национальный банк Казахстана и Банк России.\r\n",
                "Технологии — Rust, Win32 и Tesseract OCR."
            ),
        );
        if IsZoomed(window) == 0 {
            layout::initial_size(window, saved.is_some());
        }
        select_section(window, GENERAL);
        Some((window, GetDlgItem(window, NOTICE)))
    }
}

#[cfg(test)]
mod tests;
