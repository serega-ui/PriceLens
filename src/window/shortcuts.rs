use super::*;
use crate::hotkeys::{Bindings, COMMANDS, Conflict, EMPTY, Shortcut, defaults, keys};
use std::cell::{Cell, RefCell};
use windows_sys::Win32::UI::Input::{
    KeyboardAndMouse::*, RAWINPUTDEVICE, RIDEV_REMOVE, RegisterRawInputDevices,
};

pub(super) const HOTKEYS: i32 = 56;
pub(super) const KEY_HELP: i32 = 57;

thread_local! {
    static BINDINGS: Cell<Bindings> = const { Cell::new(EMPTY) };
    static UNAVAILABLE: RefCell<Vec<Shortcut>> = const { RefCell::new(Vec::new()) };
    static PENDING: Cell<Option<Shortcut>> = const { Cell::new(None) };
    static RECORDING: Cell<Option<usize>> = const { Cell::new(None) };
}

pub(super) struct Row {
    pub label: i32,
    pub key: i32,
    pub disable: i32,
    pub reset: i32,
    pub warning: i32,
}

pub(super) fn rows() -> impl Iterator<Item = Row> {
    (0..COMMANDS.len()).map(row_at)
}

fn row_at(index: usize) -> Row {
    let i = index as i32;
    Row {
        label: 59 + 3 * i,
        key: 61 + 3 * i,
        disable: 220 + 3 * i,
        reset: 221 + 3 * i,
        warning: 222 + 3 * i,
    }
}

pub(super) fn is_button(id: i32) -> bool {
    rows().any(|row| [row.key, row.disable, row.reset].contains(&id))
}

pub(super) fn show(window: HWND, visible: bool) {
    if !visible {
        cancel(window);
    }
    for id in [KEY_HELP]
        .into_iter()
        .chain(rows().flat_map(|r| [r.label, r.key, r.disable, r.reset, r.warning]))
    {
        unsafe {
            ShowWindow(
                GetDlgItem(window, id),
                if visible { SW_SHOWNA } else { SW_HIDE },
            );
        }
    }
}

pub(super) fn initialize(window: HWND) {
    clear_conflicts();
    for (row, command) in rows().zip(COMMANDS) {
        set_text(window, row.label, command.label);
    }
}

fn display(window: HWND, i: usize) {
    let row = row_at(i);
    let text = BINDINGS.get()[i].map_or_else(|| "Отключено".into(), |key| key.to_string());
    set_text(window, row.key, &text);
}

// Only request foreground keyboard input while a field is recording.
// Windows can route a registered combination to another process without WM_KEYDOWN.
fn keyboard_input(window: HWND, enable: bool) {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: if enable { 0 } else { RIDEV_REMOVE },
        hwndTarget: if enable { window } else { null_mut() },
    };
    unsafe {
        RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32);
    }
}

pub(super) fn cancel(window: HWND) {
    if let Some(i) = RECORDING.replace(None) {
        keyboard_input(window, false);
        PENDING.set(None);
        display(window, i);
    }
}

pub(super) fn populate(window: HWND, bindings: Bindings) {
    cancel(window);
    BINDINGS.set(bindings);
    for i in 0..COMMANDS.len() {
        display(window, i);
    }
    warnings(window);
}

pub(super) fn read() -> Bindings {
    BINDINGS.get()
}

fn assign(window: HWND, i: usize, key: Option<Shortcut>) {
    let mut bindings = read();
    bindings[i] = key;
    BINDINGS.set(bindings);
    if RECORDING.get().is_some() {
        cancel(window);
    } else {
        display(window, i);
    }
    warnings(window);
    update_actions(window);
    layout::reflow(window, layout::scroll(window).nPos);
    reveal_focus(window);
}

pub(super) fn click(window: HWND, id: i32) {
    cancel(window);
    for (i, row) in rows().enumerate() {
        if row.key == id {
            unsafe {
                SetFocus(GetDlgItem(window, id));
            }
            keyboard_input(window, true);
            RECORDING.set(Some(i));
            set_text(window, id, "Нажмите клавиши");
        } else if row.disable == id {
            assign(window, i, None);
        } else if row.reset == id {
            assign(window, i, defaults()[i]);
        }
    }
}

// Registered shortcuts arrive as WM_HOTKEY instead of ordinary key presses.
pub fn capture_shortcut(window: HWND, msg: &MSG) -> bool {
    let Some(i) = RECORDING.get() else {
        return false;
    };
    let (key, modifiers) = match msg.message {
        WM_HOTKEY if msg.hwnd == window => ((msg.lParam >> 16) as u16, msg.lParam as u32 & 0xffff),
        WM_KEYDOWN | WM_SYSKEYDOWN if msg.hwnd == unsafe { GetDlgItem(window, row_at(i).key) } => {
            let key = msg.wParam as u16;
            if matches!(key, VK_ESCAPE | VK_TAB) {
                cancel(window);
                return key == VK_ESCAPE;
            }
            (key, held_modifiers())
        }
        _ => return false,
    };
    if let Some(shortcut) = combination(key, modifiers) {
        assign(window, i, Some(shortcut));
    }
    true
}

fn combination(key: u16, modifiers: u32) -> Option<Shortcut> {
    if modifiers == 0 || modifiers & !(MOD_CONTROL | MOD_ALT | MOD_SHIFT) != 0 {
        return None;
    }
    let key = keys().find(|&k| u16::from(k) == key)?;
    Some(Shortcut { modifiers, key })
}

fn held_modifiers() -> u32 {
    let mut modifiers = 0;
    for (vk, flag) in [
        (VK_CONTROL, MOD_CONTROL),
        (VK_MENU, MOD_ALT),
        (VK_SHIFT, MOD_SHIFT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ] {
        if unsafe { GetKeyState(vk.into()) } < 0 {
            modifiers |= flag;
        }
    }
    modifiers
}

// Let WM_HOTKEY and ordinary keydown take precedence. On release, use the
// combination from keydown if Windows delivered neither to this window.
pub fn raw_shortcut(window: HWND, key: u16, released: bool) {
    let Some(i) = RECORDING.get() else { return };
    if released {
        if let Some(shortcut) = PENDING.take() {
            assign(window, i, Some(shortcut));
        }
    } else if let Some(shortcut) = combination(key, held_modifiers()) {
        PENDING.set(Some(shortcut));
    }
}

pub(super) fn clear_conflicts() {
    UNAVAILABLE.with_borrow_mut(Vec::clear);
}

fn unavailable(key: &Shortcut) -> bool {
    UNAVAILABLE.with_borrow(|keys| keys.contains(key))
}

pub(super) fn needs_retry() -> bool {
    read().into_iter().flatten().any(|key| unavailable(&key))
}

fn warnings(window: HWND) {
    let bindings = read();
    for (i, row) in rows().enumerate() {
        let conflict = crate::hotkeys::duplicate(&bindings, i)
            .or_else(|| bindings[i].filter(unavailable).map(Conflict::Unavailable));
        set_text(
            window,
            row.warning,
            &conflict.map(|c| c.to_string()).unwrap_or_default(),
        );
    }
}

// A conflict at startup must not activate the window or change the initial page.
pub fn report_hotkeys(window: HWND, errors: &[Conflict]) {
    if errors.is_empty() {
        return;
    }
    UNAVAILABLE.replace(
        errors
            .iter()
            .filter_map(|error| match error {
                Conflict::Unavailable(key) => Some(*key),
                Conflict::Duplicate(_) => None,
            })
            .collect(),
    );
    warnings(window);
    update_actions(window);
}

pub(super) fn conflict(window: HWND, errors: &[Conflict]) -> String {
    report_hotkeys(window, errors);
    let bindings = read();
    let i = bindings
        .iter()
        .position(|key| *key == Some(errors[0].key()))
        .unwrap_or(0);
    let message = errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\r\n");
    invalid(window, HOTKEYS, row_at(i).key, message)
}
