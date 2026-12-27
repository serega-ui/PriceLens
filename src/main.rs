#![windows_subsystem = "windows"]
mod hotkeys;
mod hover;
mod icon;
mod overlay;
mod rates;
mod recognition;
mod settings;
mod steam;
mod tooltip;
mod tray;
mod window;
use hotkeys::{Action, Hotkeys};

use std::{
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};

use windows_sys::{
    Win32::{
        Foundation::HWND,
        UI::{HiDpi::*, Input::*, WindowsAndMessaging::*},
    },
    core::w,
};

#[derive(Clone, Copy, PartialEq)]
enum Launch {
    Manual,
    Background,
    CheckRates,
}

impl Launch {
    const BACKGROUND_ARG: &str = "--background";

    fn from_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> Self {
        let mut launch = Self::Manual;
        for arg in args {
            if arg == "--check-rates" {
                return Self::CheckRates;
            }
            if arg == Self::BACKGROUND_ARG {
                launch = Self::Background;
            }
        }
        launch
    }

    fn prepare_window(self, window: HWND, prefs: settings::Settings) {
        window::populate(window, prefs);
        match self {
            Self::Manual => open_command(window, Action::Open, false),
            Self::Background => {}
            Self::CheckRates => unsafe {
                SetWindowTextW(window, w!("PriceLens — Контрольные курсы"));
            },
        }
    }

    fn present_rates(self, window: HWND, official: &rates::Status, tray: &mut tray::Tray) -> bool {
        let effective = window::show_rates(window, official);
        self == Self::Background && tray.update_rates(&effective)
    }
}

fn main() {
    // All window handles and message dispatch stay on this thread.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let launch = Launch::from_args(std::env::args_os().skip(1));
        let background = launch == Launch::Background;
        let control = launch == Launch::CheckRates;
        let Some(instance) = window::single_instance(launch) else {
            return;
        };
        let Some((window, label)) =
            window::create_at(window::placement::load(&settings::directory()))
        else {
            return;
        };

        let Ok(overlay) = overlay::Overlay::new() else {
            if background {
                return;
            }
            MessageBoxW(
                window,
                w!("Не удалось создать окно подсказки"),
                w!("PriceLens"),
                MB_ICONERROR,
            );
            return;
        };
        // Observe wheel messages without taking focus or suppressing Steam input.
        let mouse = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: window,
        };
        let wheel_available =
            RegisterRawInputDevices(&mouse, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0;
        let mut prefs = settings::Settings::load(&settings::directory()).unwrap_or_else(|_| {
            if !background {
                MessageBoxW(
                    window,
                    w!("Не удалось прочитать настройки. Автозапуск оставлен без изменений."),
                    w!("PriceLens"),
                    MB_ICONWARNING,
                );
            }
            settings::Settings {
                autostart: false,
                ..Default::default()
            }
        });
        if prefs.migrate_startup(launch, settings::RUN_KEY).is_err() {
            prefs.autostart = false;
            MessageBoxW(
                window,
                w!("Не удалось включить автозапуск. Повторите попытку в настройках."),
                w!("PriceLens"),
                MB_ICONWARNING,
            );
        }
        launch.prepare_window(window, prefs);
        let _instance = instance.window_ready();
        let mut tray = tray::Tray::new(window);
        let mut retry = Some(Instant::now());
        let mut failures = 0;
        let mut hotkeys = Hotkeys::new(window);
        if !control {
            window::report_hotkeys(window, &hotkeys.apply(prefs.hotkeys));
        }
        let (refresh, updates) = rates::start(control);
        let mut official = if control {
            rates::Status::control()
        } else {
            rates::Status::default()
        };
        let mut redraw = true;
        let mut hover = hover::Hover::new(prefs.delay());
        let (send, results) = recognition::start();
        'running: while IsWindow(window) != 0 {
            if retry.is_some_and(|time| Instant::now() >= time) {
                if tray.sync(hover.enabled()) {
                    retry = None;
                    failures = 0;
                } else {
                    if !background {
                        failures += 1;
                    }
                    if failures >= 6 {
                        if MessageBoxW(
                            window,
                            w!(
                                "Не удалось добавить PriceLens в трей. Повторить попытку? При отмене программа завершится."
                            ),
                            w!("PriceLens"),
                            MB_RETRYCANCEL | MB_ICONWARNING,
                        ) != IDRETRY
                        {
                            break;
                        }
                        failures = 0;
                    }
                    retry = Some(Instant::now() + Duration::from_secs(2));
                }
            }
            let mut msg = std::mem::zeroed();
            let mut scrolled = false;
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if window::capture_shortcut(window, &msg) {
                    continue;
                }
                match msg.message {
                    window::EXIT if msg.hwnd == window => {
                        if window::handle_exit(
                            window,
                            msg.wParam,
                            &settings::directory(),
                            (!control).then_some(&mut hotkeys),
                        ) {
                            break 'running;
                        }
                        redraw = true;
                        continue;
                    }
                    window::RESTORE_TRAY => {
                        retry = Some(Instant::now());
                        continue;
                    }
                    window::TRAY_CLICK | window::TOGGLE | WM_HOTKEY if msg.hwnd == window => {
                        let action = if msg.message == window::TOGGLE {
                            Some(Action::Toggle)
                        } else if msg.message == WM_HOTKEY {
                            let Some(action) = hotkeys.action(msg.wParam, msg.lParam) else {
                                continue;
                            };
                            Some(action)
                        } else {
                            None
                        };
                        if action != Some(Action::Refresh) {
                            hover.invalidate();
                            overlay.hide();
                        }
                        match action.or_else(|| tray.action(msg.lParam as u32, hover.enabled())) {
                            Some(command @ (Action::Open | Action::Diagnostics)) => {
                                if IsWindowVisible(window) == 0 {
                                    redraw = true;
                                }
                                open_command(window, command, msg.message == WM_HOTKEY);
                            }
                            Some(Action::Refresh) => {
                                let _ = refresh.try_send(());
                            }
                            Some(Action::Toggle) => {
                                hover.set_enabled(!hover.enabled());
                                window::set_recognition(window, hover.enabled());
                                retry = Some(Instant::now());
                            }
                            Some(Action::Exit) => {
                                if window::request_exit(window) {
                                    break 'running;
                                }
                                redraw = true;
                            }
                            None => {}
                        }
                        continue;
                    }
                    window::APPLY => {
                        match window::apply(
                            window,
                            &settings::directory(),
                            (!control).then_some(&mut hotkeys),
                        ) {
                            Ok(next) => {
                                prefs = next;
                                redraw = true;
                                hover.set_delay(prefs.delay());
                            }
                            Err(error) => window::show_error(window, &error),
                        }
                        continue;
                    }
                    window::REFRESH => {
                        let _ = refresh.try_send(());
                        continue;
                    }
                    WM_KEYDOWN if msg.wParam == 13 && IsChild(window, msg.hwnd) != 0 => {
                        if window::dropdown_open(msg.hwnd) {
                            DispatchMessageW(&msg);
                        } else if window::choosing_close(window)
                            || window::is_action_button(msg.hwnd)
                        {
                            SendMessageW(msg.hwnd, BM_CLICK, 0, 0);
                        } else {
                            window::request_apply(window);
                        }
                        continue;
                    }
                    _ => {}
                }
                if msg.message == WM_INPUT && process_input_and_detect_wheel(window, msg.lParam) {
                    scrolled = true;
                }
                if msg.message == WM_RBUTTONUP && (msg.hwnd == window || msg.hwnd == label) {
                    let _ = refresh.try_send(());
                }
                if IsChild(window, msg.hwnd) != 0 && IsDialogMessageW(window, &msg) != 0 {
                    if msg.message == WM_KEYDOWN {
                        window::reveal_focus(window);
                    }
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let target = if scrolled || !hover.enabled() {
                None
            } else {
                steam::active()
            };
            while let Ok(update) = updates.try_recv() {
                official = update;
                redraw = true;
            }
            let status = official.effective(prefs.manual);
            let mut completed = None;
            let mut report = None;
            while let Ok(event) = results.try_recv() {
                match event {
                    recognition::Event::Completed(offer, metrics) => {
                        completed = Some(offer);
                        report = metrics;
                    }
                    recognition::Event::Unloaded => {
                        if completed.is_some() {
                            completed = Some(None);
                            report = None;
                        }
                        hover.dismiss_offer();
                        overlay.hide();
                    }
                }
            }
            let step = hover.advance(
                target,
                Instant::now(),
                completed,
                |target: steam::Target| {
                    let start = window::start_capture();
                    let capture = target.capture();
                    if let Some(area) = &capture {
                        if let Some(start) = start {
                            window::record_capture(start);
                            window::begin_request(
                                window,
                                &area.frame,
                                &area.region,
                                target.pointer.position(),
                            );
                        }
                    } else if start.is_some() {
                        window::clear_request(window, "Не удалось выделить область цены");
                    }
                    capture
                },
                steam::Target::unchanged,
            );
            let mut shown = None;
            if redraw {
                let mut message = tooltip::control_text(&status);
                if !wheel_available {
                    message.push_str("\r\nНедоступно отслеживание колеса мыши");
                }
                let text: Vec<_> = message.encode_utf16().chain([0]).collect();
                SetWindowTextW(label, text.as_ptr());
                if launch.present_rates(window, &official, &mut tray) {
                    retry = Some(Instant::now());
                }
            }
            if redraw || step.redraw {
                if let (Some(target), Some(offer), Some(region)) =
                    (target, hover.offer(), hover.region())
                {
                    // Keep the entire watched area clear of our layered window.
                    let (above, below) = region.vertical_span();
                    let gap = above.max(below) as i32 + 4;
                    let text = tooltip::offer_lines(offer, &status, prefs.tooltip);
                    match overlay.show(target.pointer, gap, &text, prefs.tooltip, || {
                        target.unchanged(region)
                    }) {
                        Ok(true) => {
                            if step.accepted && report.is_some() {
                                shown = Some(Instant::now());
                            }
                        }
                        Ok(false) => hover.invalidate(),
                        Err(_) => {
                            overlay.hide();
                            SetWindowTextW(label, w!("Не удалось показать подсказку"));
                        }
                    }
                } else {
                    overlay.hide();
                }
            }
            if !hover.recognizing()
                && let Some(capture) = window::take_capture()
            {
                if step.accepted
                    && let Some(report) = report
                    && let Some(started) = hover.started()
                {
                    capture.finish(window, started, &report, shown);
                    window::finish_request(window, &report.text.join(" · "), hover.offer());
                } else {
                    window::clear_request(window, "Распознавание отменено");
                }
            }
            redraw = false;
            if let Some(frame) = step.frame {
                let diagnostics = window::monitor_request();
                let _ = send.send(recognition::Request { frame, diagnostics });
            }
            thread::sleep(Duration::from_millis(20));
        }
        drop(hotkeys);
        drop(tray);
        if !control {
            window::placement::save(window, &settings::directory());
        }
        DestroyWindow(window);
    }
}

fn open_command(window: windows_sys::Win32::Foundation::HWND, command: Action, hotkey: bool) {
    if command == Action::Diagnostics {
        window::toggle_diagnostics(window);
    } else {
        unsafe {
            ShowWindow(
                window,
                if IsIconic(window) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            // STARTUPINFO can override the first ShowWindow with SW_HIDE.
            if IsWindowVisible(window) == 0 {
                ShowWindow(window, SW_SHOW);
            }
            SetForegroundWindow(window);
        }
        if hotkey {
            window::open_settings(window);
        }
    }
}

fn process_input_and_detect_wheel(
    window: windows_sys::Win32::Foundation::HWND,
    input: isize,
) -> bool {
    unsafe {
        let mut raw: RAWINPUT = std::mem::zeroed();
        let mut size = size_of::<RAWINPUT>() as u32;
        let bytes = GetRawInputData(
            input as HRAWINPUT,
            RID_INPUT,
            (&mut raw as *mut RAWINPUT).cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if bytes == u32::MAX {
            return false;
        }
        if raw.header.dwType == RIM_TYPEKEYBOARD {
            let key = raw.data.keyboard;
            window::raw_shortcut(window, key.VKey, u32::from(key.Flags) & RI_KEY_BREAK != 0);
        }
        bytes == size_of::<RAWINPUT>() as u32
            && raw.header.dwType == RIM_TYPEMOUSE
            && u32::from(raw.data.mouse.Anonymous.Anonymous.usButtonFlags)
                & (RI_MOUSE_WHEEL | RI_MOUSE_HWHEEL)
                != 0
    }
}
