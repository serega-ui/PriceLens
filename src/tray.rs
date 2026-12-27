use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const CALLBACK: u32 = WM_APP + 1;

use crate::{hotkeys::Action, icon::Icon};

pub struct Tray {
    data: NOTIFYICONDATAW,
    missing_rates: bool,
    warned: bool,
    notify: fn(u32, &NOTIFYICONDATAW) -> bool,
    track: fn(HWND, HMENU) -> i32,
}

fn track_menu(window: HWND, menu: HMENU) -> i32 {
    unsafe {
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(window);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            window,
            std::ptr::null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        choice
    }
}

impl Tray {
    pub fn new(window: HWND) -> Self {
        unsafe {
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: window,
                uID: 1,
                uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
                uCallbackMessage: CALLBACK,
                ..std::mem::zeroed()
            };
            Self {
                data,
                missing_rates: false,
                warned: false,
                notify: |command, data| Shell_NotifyIconW(command, data) != 0,
                track: track_menu,
            }
        }
    }

    // Keep an existing warning until the retry returns a rate or finishes.
    pub fn update_rates(&mut self, status: &crate::rates::Status) -> bool {
        if status.updated.is_none() && status.rates.is_empty() {
            return false;
        }
        let changed = self.missing_rates != status.suggest_manual;
        self.missing_rates = status.suggest_manual;
        changed
    }

    pub fn sync(&mut self, enabled: bool) -> bool {
        let (icon, tip) = if enabled {
            (Icon::PriceLens, "PriceLens")
        } else {
            (Icon::Paused, "PriceLens — распознавание на паузе")
        };
        let mut data = self.data;
        // The tray is on the primary display, independently of the settings window.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
        data.hIcon = icon.load(size);
        if data.hIcon.is_null() {
            return false;
        }
        let warning = if self.missing_rates {
            " · Нет курсов"
        } else {
            ""
        };
        write_text(&mut data.szTip, &format!("{tip}{warning}"));
        // Keep the tip after Explorer restarts, without repeating the notification.
        if self.missing_rates != self.warned {
            data.uFlags |= NIF_INFO;
            if self.missing_rates {
                data.dwInfoFlags = NIIF_WARNING;
                write_text(&mut data.szInfoTitle, "PriceLens — нет курсов");
                write_text(
                    &mut data.szInfo,
                    "Откройте «Курсы валют» в настройках и введите курс вручную или повторите обновление.",
                );
            }
        }
        let shown = (self.notify)(NIM_MODIFY, &data) || (self.notify)(NIM_ADD, &data);
        unsafe { DestroyIcon(data.hIcon) };
        if shown {
            self.warned = self.missing_rates;
        }
        shown
    }

    pub fn action(&self, event: u32, enabled: bool) -> Option<Action> {
        match event {
            WM_LBUTTONUP => Some(Action::Open),
            WM_RBUTTONUP => self.menu(enabled),
            _ => None,
        }
    }

    fn menu(&self, enabled: bool) -> Option<Action> {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(
                menu,
                MF_STRING | MF_GRAYED,
                0,
                if crate::recognition::loaded() {
                    w!("Модель OCR загружена")
                } else {
                    w!("Модель OCR выгружена")
                },
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, 1, w!("Настройки"));
            AppendMenuW(
                menu,
                MF_STRING,
                2,
                if enabled {
                    w!("Приостановить распознавание")
                } else {
                    w!("Возобновить распознавание")
                },
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, 3, w!("Выход"));
            let choice = (self.track)(self.data.hWnd, menu);
            DestroyMenu(menu);
            match choice {
                1 => Some(Action::Open),
                2 => Some(Action::Toggle),
                3 => Some(Action::Exit),
                _ => None,
            }
        }
    }
}

fn write_text(buffer: &mut [u16], text: &str) {
    for (dest, ch) in buffer.iter_mut().zip(text.encode_utf16()) {
        *dest = ch;
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        (self.notify)(NIM_DELETE, &self.data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, ptr::null_mut};

    #[test]
    fn left_click_opens_settings_and_right_click_offers_the_current_commands() {
        fn choose(menu: HMENU, text: &str) -> i32 {
            unsafe {
                for pos in 0..GetMenuItemCount(menu) as u32 {
                    let mut label = [0; 64];
                    let len = GetMenuStringW(menu, pos, label.as_mut_ptr(), 64, MF_BYPOSITION);
                    if text
                        .encode_utf16()
                        .eq(label[..len as usize].iter().copied())
                    {
                        return GetMenuItemID(menu, pos as i32) as i32;
                    }
                }
            }
            panic!("Missing menu item {text}");
        }
        let mut tray = Tray::new(null_mut());
        tray.notify = |_, _| true;
        assert_eq!(tray.action(WM_LBUTTONUP, false), Some(Action::Open));
        tray.track = |_, menu| choose(menu, "Настройки");
        assert_eq!(tray.action(WM_RBUTTONUP, true), Some(Action::Open));
        tray.track = |_, menu| choose(menu, "Приостановить распознавание");
        assert_eq!(tray.action(WM_RBUTTONUP, true), Some(Action::Toggle));
        tray.track = |_, menu| choose(menu, "Возобновить распознавание");
        assert_eq!(tray.action(WM_RBUTTONUP, false), Some(Action::Toggle));
        tray.track = |_, menu| choose(menu, "Выход");
        assert_eq!(tray.action(WM_RBUTTONUP, false), Some(Action::Exit));
        tray.track = |_, _| 0;
        assert_eq!(tray.action(WM_RBUTTONUP, true), None);
    }

    #[test]
    fn missing_rates_warn_once_and_the_tip_tracks_recovery_even_after_pause() {
        thread_local! {
            static TIP: Cell<String> = Cell::default();
            static WARNINGS: Cell<usize> = const { Cell::new(0) };
        }
        let mut tray = Tray::new(null_mut());
        tray.notify = |command, data| {
            if command == NIM_DELETE {
                return true;
            }
            TIP.set(String::from_utf16_lossy(&data.szTip));
            if data.uFlags & NIF_INFO != 0 && data.szInfo[0] != 0 {
                assert_eq!(data.dwInfoFlags, NIIF_WARNING);
                assert!(String::from_utf16_lossy(&data.szInfo).contains("вручную"));
                WARNINGS.set(WARNINGS.get() + 1);
            }
            true
        };
        let (window, _) = crate::window::create_at(None).unwrap();
        let login = crate::Launch::from_args(["--background".into()]);
        login.prepare_window(window, Default::default());
        let pending = crate::rates::Status::default();
        let offline = crate::rates::Status {
            updated: Some(0),
            suggest_manual: true,
            ..pending
        };
        assert!(tray.sync(true));
        assert_eq!(WARNINGS.get(), 0);
        assert!(login.present_rates(window, &offline, &mut tray));
        assert_eq!(unsafe { IsWindowVisible(window) }, 0);
        assert!(tray.sync(true));
        assert!(TIP.take().contains("Нет курсов"));
        assert!(!login.present_rates(window, &pending, &mut tray));
        assert!(tray.sync(false));
        let paused = TIP.take();
        assert!(paused.contains("Нет курсов") && paused.contains("на паузе"));
        let mut prefs = crate::settings::Settings::default();
        prefs.manual.usd_rub = pricelens::Rate::manual("80");
        crate::window::populate(window, prefs);
        assert!(login.present_rates(window, &offline, &mut tray));
        assert!(tray.sync(false));
        assert!(!TIP.take().contains("Нет курсов"));
        assert_eq!(WARNINGS.get(), 1);
        unsafe { DestroyWindow(window) };
    }

    #[test]
    fn shell_shows_manual_pause_even_after_explorer_restarts() {
        // Model the Shell's icon table for a single window and ID.
        thread_local! { static SHOWN: Cell<Option<u16>> = const { Cell::new(None) }; }
        let mut tray = Tray::new(null_mut());
        tray.notify = |command, data| {
            assert_eq!(data.uID, 1);
            if command == NIM_DELETE {
                SHOWN.set(None);
                return true;
            }
            if (command == NIM_MODIFY) != SHOWN.get().is_some() {
                return false;
            }
            assert_ne!(data.uFlags & NIF_ICON, 0);
            SHOWN.set(Some(crate::icon::resource_and_size(data.hIcon).0));
            true
        };
        assert!(tray.sync(true));
        assert_eq!(SHOWN.get(), Some(1));
        assert!(tray.sync(false));
        assert_eq!(SHOWN.get(), Some(2));
        SHOWN.set(None);
        assert!(tray.sync(false));
        assert_eq!(SHOWN.get(), Some(2));
        assert!(tray.sync(true));
        assert_eq!(SHOWN.get(), Some(1));
        drop(tray);
        assert_eq!(SHOWN.get(), None);
    }
}
