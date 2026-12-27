use super::*;
use crate::rates::NBK_USD;

fn startup_and_retry() -> [Vec<crate::rates::Status>; 2] {
    use pricelens::{Bank, RateCache, Refresh};
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "pricelens-launch-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut cache = RateCache::open(dir.clone());
    let mut offline = Vec::new();
    let mut retry = Vec::new();
    cache.refresh(
        day,
        Refresh::Automatic,
        |_| None,
        |snapshot| {
            offline.push(crate::rates::Status::from_cache(snapshot, day));
        },
    );
    cache.refresh(
        day,
        Refresh::Command,
        |bank| match bank {
            Bank::Nbk => Some(NBK_USD.to_vec()),
            Bank::Cbr => None,
        },
        |snapshot| {
            retry.push(crate::rates::Status::from_cache(snapshot, day));
        },
    );
    std::fs::remove_dir_all(dir).unwrap();
    [offline, retry]
}

#[test]
fn background_launch_stays_hidden_until_user_opens_settings_after_bank_failure() {
    let (window, _) = create_window().unwrap();
    let launch = crate::Launch::from_args(["--background".into()]);
    launch.prepare_window(window, Settings::default());
    let mut tray = crate::tray::Tray::new(window);
    unsafe {
        assert_eq!(IsWindowVisible(window), 0);
        let [offline, _] = startup_and_retry();
        for status in offline {
            launch.present_rates(window, &status, &mut tray);
            assert_eq!(IsWindowVisible(window), 0);
            assert_ne!(GetForegroundWindow(), window);
        }
        crate::open_command(window, crate::Action::Open, false);
        assert!(!choosing_close(window));
        assert!(label_text(window, RATE_STATUS).contains("вручную"));
        SendDlgItemMessageW(window, RATES, BM_CLICK, 0, 0);
        SendDlgItemMessageW(window, USD_KZT, BM_CLICK, 0, 0);
        assert_ne!(IsWindowVisible(GetDlgItem(window, USD_KZT_EDIT)), 0);
        drop(tray);
        DestroyWindow(window);
    }
}

#[test]
fn tray_and_settings_hotkey_keep_the_settings_draft_after_a_late_bank_reply() {
    let (window, _) = create_window().unwrap();
    let launch = crate::Launch::Background;
    launch.prepare_window(window, Settings::default());
    let mut tray = crate::tray::Tray::new(window);
    unsafe {
        crate::open_command(window, crate::Action::Open, false);
        SendDlgItemMessageW(window, RATES, BM_CLICK, 0, 0);
        SendDlgItemMessageW(window, USD_KZT, BM_CLICK, 0, 0);
        set_text(window, USD_KZT_EDIT, "501,");
        SendMessageW(window, WM_COMMAND, TO_TRAY as usize, 0);
        let [_, retry] = startup_and_retry();
        for status in retry {
            launch.present_rates(window, &status, &mut tray);
            assert_eq!(IsWindowVisible(window), 0);
        }
        assert!(label_text(window, RATE_STATUS).contains("1/3"));
        for hotkey in [false, true] {
            crate::open_command(window, crate::Action::Open, hotkey);
            assert_ne!(IsWindowVisible(GetDlgItem(window, USD_KZT_EDIT)), 0);
            assert_eq!(input(window, USD_KZT_EDIT).as_deref(), Some("501,"));
            SendMessageW(window, WM_COMMAND, TO_TRAY as usize, 0);
        }
        drop(tray);
        DestroyWindow(window);
    }
}

#[test]
fn manual_launch_opens_general_before_any_bank_reply_and_keeps_the_draft() {
    let (window, _) = create_window().unwrap();
    let launch = crate::Launch::from_args([]);
    launch.prepare_window(window, Settings::default());
    let mut tray = crate::tray::Tray::new(window);
    unsafe {
        assert_ne!(IsWindowVisible(GetDlgItem(window, DELAY)), 0);
        assert_eq!(label_text(window, HEADING), "Основные");
        set_text(window, DELAY, "615");
        let [offline, retry] = startup_and_retry();
        for (updates, message) in [(offline, "вручную"), (retry, "1/3")] {
            for status in updates {
                assert!(!launch.present_rates(window, &status, &mut tray));
                assert_ne!(IsWindowVisible(GetDlgItem(window, DELAY)), 0);
                assert_eq!(input(window, DELAY).as_deref(), Some("615"));
            }
            assert!(label_text(window, RATE_STATUS).contains(message));
        }
        drop(tray);
        DestroyWindow(window);
    }
}

#[test]
fn check_rates_launch_starts_hidden_with_control_rates() {
    let (window, _) = create_window().unwrap();
    let launch = crate::Launch::from_args(["--check-rates".into()]);
    launch.prepare_window(window, Settings::default());
    let (_, updates) = crate::rates::start(launch == crate::Launch::CheckRates);
    show_rates(window, &updates.try_recv().unwrap());
    unsafe {
        assert_eq!(IsWindowVisible(window), 0);
        crate::open_command(window, crate::Action::Open, false);
        assert_eq!(label_text(window, RATE_STATUS), "Контрольные курсы 3/3");
        DestroyWindow(window);
    }
}

#[path = "../../tests/recognition/metrics.rs"]
mod metrics;

#[test]
#[ignore = "run alone in release mode, displays a native tooltip"]
fn profile_tooltip() {
    use crate::{
        overlay::{Overlay, ScreenPointer},
        rates::Status,
        tooltip,
    };
    use pricelens::{Currency, OcrSession, Offer};
    use std::time::{Duration, Instant};
    let frame = metrics::price((32, 15));
    let (window, _) = create_window().unwrap();
    unsafe {
        SendDlgItemMessageW(window, DIAGNOSTICS, BM_CLICK, 0, 0);
    }
    let overlay = Overlay::new().unwrap();
    let pointer =
        ScreenPointer::at(windows_sys::Win32::Foundation::POINT { x: 200, y: 200 }).unwrap();
    let style = Tooltip::default();
    let rates = Status::control();
    let mut session = OcrSession::default();
    let mut repeats = Vec::new();
    let mut totals = Vec::new();
    let mut cpu = 0;
    let mut memory = Vec::new();
    let mut correct = 0;
    // Measure cold + 20 warm hovers, then stress the same session without sleeps.
    for i in 0..1000 {
        let started = Instant::now();
        if i <= 20 {
            std::thread::sleep(Duration::from_millis(300));
        }
        let timing = start_capture().unwrap();
        let region = frame.price_region().unwrap();
        record_capture(timing);
        begin_request(window, &frame, &region, pointer.position());
        let (offer, report) = session.measure(&frame, monitor_request().unwrap());
        let offer = offer.unwrap();
        let report = report.unwrap();
        let lines = tooltip::offer_lines(&offer, &rates, style);
        assert!(overlay.show(pointer, 24, &lines, style, || true).unwrap());
        let end = Instant::now();
        if i <= 20 {
            cpu += cpu::process_ticks().unwrap() - timing.ticks.unwrap();
        }
        take_capture()
            .unwrap()
            .finish(window, started, &report, Some(end));
        finish_request(window, &report.text.join(" · "), Some(&offer));
        overlay.hide();
        if matches!(i, 0 | 10 | 20) || (i + 1) % 100 == 0 {
            memory.push(metrics::memory());
        }
        if matches!(offer, Offer::Single(r) if r.amount.minor == 268000 && r.amount.currency == Currency::KZT)
        {
            correct += 1;
        }
        let elapsed = (end - timing.instant).as_secs_f64() * 1000.;
        let total = (end - started).as_secs_f64() * 1000.;
        if i == 0 {
            println!("first_ms={elapsed:.2} total_ms={total:.2}");
        } else if i <= 20 {
            repeats.push(elapsed);
            totals.push(total);
        }
    }
    unsafe {
        DestroyWindow(window);
    }
    metrics::print_latency("after_delay", repeats);
    metrics::print_latency("total", totals);
    println!(
        "correct={correct}/1000 cpu_ms/request={:.2} private_MB={memory:.2?}",
        cpu as f64 / 10_000. / 21.
    );
}

fn with_modifiers(keys: &[u16], press: impl FnOnce()) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    struct Restore([u8; 256]);
    impl Drop for Restore {
        fn drop(&mut self) {
            unsafe {
                SetKeyboardState(self.0.as_ptr());
            }
        }
    }
    let mut saved = Restore([0; 256]);
    let mut held = [0; 256];
    for &key in keys {
        held[key as usize] = 128;
    }
    unsafe {
        assert_ne!(GetKeyboardState(saved.0.as_mut_ptr()), 0);
        assert_ne!(SetKeyboardState(held.as_ptr()), 0);
    }
    press();
}

#[test]
fn record_cancel_disable_and_restore_shortcut() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let (window, _) = create_window().unwrap();
        populate(window, Settings::default());
        ShowWindow(window, SW_SHOWNOACTIVATE);
        select_section(window, HOTKEYS);
        let row = shortcuts::rows().next().unwrap();
        let click = |id| {
            SetFocus(GetDlgItem(window, id));
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        };
        click(row.key);
        assert!(label_text(window, row.key).contains("Нажмите"));
        let press = |key: u16| {
            capture_shortcut(
                window,
                &MSG {
                    hwnd: GetDlgItem(window, row.key),
                    message: WM_KEYDOWN,
                    wParam: key.into(),
                    ..std::mem::zeroed()
                },
            )
        };
        with_modifiers(&[], || {
            assert!(press(VK_A));
            assert!(press(VK_ESCAPE));
        });
        assert_eq!(label_text(window, row.key), "Ctrl+Alt+C");
        assert!(!has_changes(window));
        click(row.key);
        with_modifiers(&[VK_SHIFT, VK_CONTROL], || {
            assert!(press(VK_F12));
            assert!(press(VK_F11));
        });
        assert_eq!(label_text(window, row.key), "Ctrl+Shift+F11");
        click(row.disable);
        assert_eq!(read(window).unwrap().hotkeys[0], None);
        click(row.reset);
        assert_eq!(read(window).unwrap().hotkeys, crate::hotkeys::defaults());
        DestroyWindow(window);
    }
}

#[test]
fn diagnostics_hotkey_preserves_active_price_window() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    unsafe {
        let (prices, _) = create_window().unwrap();
        let (window, _) = create_window().unwrap();
        ShowWindow(prices, SW_SHOWNORMAL);
        assert_eq!(GetActiveWindow(), prices);
        for enabled in [true, false] {
            toggle_diagnostics(window);
            assert_eq!(diagnostics_selected(window), enabled);
            assert_ne!(IsWindowVisible(window), 0);
            let mut above = GetWindow(prices, GW_HWNDPREV);
            while !above.is_null() {
                assert_ne!(above, window, "PriceLens obscured the price window");
                above = GetWindow(above, GW_HWNDPREV);
            }
            assert_eq!(
                GetActiveWindow(),
                prices,
                "PriceLens took focus from the price window"
            );
        }
        DestroyWindow(window);
        DestroyWindow(prices);
    }
}

#[test]
fn first_bank_reports_success_and_missing_pair_while_second_is_pending() {
    use pricelens::{Bank, RateCache, Refresh};
    use std::sync::{Mutex, mpsc};
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let dir = std::env::temp_dir().join(format!("pricelens-pending-{}", std::process::id()));
    let mut cache = RateCache::open(dir.clone());
    let (release, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let (window, _) = create_window().unwrap();
    let mut first = None;
    cache.refresh(
        day,
        Refresh::Command,
        |bank| match bank {
            Bank::Nbk => Some(NBK_USD.to_vec()),
            Bank::Cbr => {
                wait.lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .unwrap();
                None
            }
        },
        |snapshot| {
            if first.is_none() {
                show_rates(window, &crate::rates::Status::from_cache(snapshot, day));
                first = Some(
                    [RUB_KZT_VALUE, USD_KZT_VALUE, USD_RUB_VALUE].map(|id| label_text(window, id)),
                );
                release.send(()).unwrap();
            }
        },
    );
    unsafe {
        DestroyWindow(window);
    }
    std::fs::remove_dir_all(dir).unwrap();
    let [rub, usd, waiting] = first.unwrap();
    assert!(rub.contains("нет данных"));
    assert!(usd.contains("обновлено"));
    assert!(waiting.contains("загрузка"));
}

#[test]
fn offline_cards_distinguish_missing_and_saved_rates_after_restart() {
    use crate::rates::Status;
    use pricelens::{Bank, RateCache, Refresh};
    let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
    let dir = std::env::temp_dir().join(format!("pricelens-cards-{}", std::process::id()));
    let mut cache = RateCache::open(dir.clone());
    cache.refresh(
        day(21),
        Refresh::Command,
        |bank| match bank {
            Bank::Nbk => Some(NBK_USD.to_vec()),
            Bank::Cbr => None,
        },
        |_| {},
    );
    let mut restarted = RateCache::open(dir.clone());
    std::fs::remove_dir_all(&dir).unwrap();
    restarted.refresh(day(24), Refresh::Automatic, |_| None, |_| {});
    unsafe {
        let (window, _) = create_window().unwrap();
        show_rates(window, &Status::from_cache(&restarted, day(24)));
        let saved = label_text(window, USD_KZT_VALUE);
        assert!(saved.contains("Сбой") && saved.contains("из кеша") && !saved.contains("старше"));
        let missing = label_text(window, USD_RUB_VALUE);
        assert!(missing.contains("Банк России") && missing.contains("нет данных"));
        show_rates(window, &Status::from_cache(&restarted, day(25)));
        assert!(label_text(window, USD_KZT_VALUE).contains("старше 3 дней"));
        let mut empty = RateCache::open(dir);
        empty.refresh(day(25), Refresh::Command, |_| None, |_| {});
        show_rates(window, &Status::from_cache(&empty, day(25)));
        assert!(label_text(window, RATE_STATUS).contains("вручную"));
        DestroyWindow(window);
    }
}

#[test]
fn upgrade_from_0_9_0_keeps_manual_and_cached_rates_until_the_user_switches_back() {
    use crate::rates::Status;
    use pricelens::{Amount, Bank, Currency::USD, RateCache, Refresh};
    use std::fs;

    // Fixed 0.9.0 files, independent of the current settings and cache writers.
    let dir = std::env::temp_dir().join(format!("pricelens-090-{}", std::process::id()));
    let rates = dir.join("rates");
    fs::create_dir_all(&rates).unwrap();
    fs::write(
        dir.join("settings.txt"),
        "false\n750\n5,25\n500\n\n19 true 20 above-left 3 false\nCtrl+Shift+F8\nCtrl+Alt+S\noff\nCtrl+Alt+D\nsystem\n",
    )
    .unwrap();
    fs::write(rates.join("RUB-KZT"), "НБК\t2026-12-19\t5\t1\n").unwrap();
    fs::write(rates.join("USD-KZT"), "НБК\t2026-12-19\t490\t1\n").unwrap();
    fs::write(rates.join("USD-RUB"), "Банк России\t2026-12-20\t80\t1\n").unwrap();

    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let mut cache = RateCache::open(rates);
    cache.refresh(day, Refresh::Automatic, |_| None, |_| {});
    let (window, _) = create_window().unwrap();
    populate(window, Settings::load(&dir).unwrap());
    let ten_usd = Amount {
        currency: USD,
        minor: 1000,
    };
    let equivalents = |cache: &RateCache| {
        show_rates(window, &Status::from_cache(cache, day))
            .rates
            .equivalents(&ten_usd, read(window).unwrap().tooltip.precision)
    };
    assert_eq!(
        equivalents(&cache),
        ["5 000,000 ₸", "800,000 ₽ (Банк России, 20.12.2026)"]
    );
    unsafe {
        SendDlgItemMessageW(window, RATES, BM_CLICK, 0, 0);
        assert!(label_text(window, RUB_KZT_VALUE).contains("5 • НБК, 19.12.2026 • из кеша"));
        SendDlgItemMessageW(window, USD_KZT, BM_CLICK, 0, 0);
    }
    apply(window, &dir, None).unwrap();
    assert_eq!(
        equivalents(&cache),
        [
            "4 900,000 ₸ (НБК, 19.12.2026)",
            "800,000 ₽ (Банк России, 20.12.2026)"
        ]
    );
    cache.refresh(
        day,
        Refresh::Command,
        |bank| (bank == Bank::Nbk).then(|| NBK_USD.to_vec()),
        |_| {},
    );
    assert_eq!(
        equivalents(&cache),
        [
            "5 100,000 ₸ (НБК, 21.12.2026)",
            "800,000 ₽ (Банк России, 20.12.2026)"
        ]
    );
    unsafe { DestroyWindow(window) };
    let saved = Settings::load(&dir).unwrap();
    assert!(saved.manual.usd_kzt.is_none());
    assert_eq!(saved.manual.rub_kzt.unwrap().decimal(), "5,25");
    assert!(!saved.autostart);
    assert_eq!(saved.delay_ms, 750);
    assert_eq!(saved.hotkeys[0].unwrap().to_string(), "Ctrl+Shift+F8");
    assert_eq!(saved.hotkeys[2], None);
    assert_eq!(saved.window_theme, WindowTheme::System);
    assert_eq!(
        saved.tooltip,
        Tooltip {
            font: 19,
            light: true,
            transparency: 20,
            position: Position::AboveLeft,
            precision: 3,
            savings: false,
        }
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bank_refresh_preserves_applied_and_unfinished_manual_rates() {
    unsafe {
        let (window, _) = create_window().unwrap();
        let mut settings = Settings::default();
        settings.manual.usd_kzt = Rate::manual("505");
        settings.manual.usd_rub = Rate::manual("84");
        populate(window, settings);
        let click = |id| SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        click(RATES);
        set_text(window, USD_KZT_EDIT, "52,");
        let mut official = crate::rates::Status::default();
        show_rates(window, &official);
        assert!(label_text(window, UPDATE).contains("Обновление"));
        official.rates = DirectRates::from_nbk_rss(NBK_USD);
        official.updated = Some(1);
        show_rates(window, &official);
        assert!(label_text(window, USD_KZT_VALUE).contains("510 • НБК, 21.12.2026"));
        assert!(label_text(window, RATE_STATUS).contains("2/3"));
        assert_eq!(input(window, USD_KZT_EDIT).unwrap(), "52,");
        click(DISCARD);
        assert_eq!(input(window, USD_KZT_EDIT).unwrap(), "505");
        click(USD_KZT);
        let saved = read(window).unwrap();
        assert!(saved.manual.usd_kzt.is_none());
        assert_eq!(saved.manual.usd_rub.unwrap().decimal(), "84");
        DestroyWindow(window);
    }
}

#[test]
fn manual_entry_checks_enabled_pairs_and_preserves_input_during_refresh() {
    unsafe {
        let (window, _) = create_window().unwrap();
        populate(window, Settings::default());
        SendDlgItemMessageW(window, RATES, BM_CLICK, 0, 0);
        SendDlgItemMessageW(window, USD_RUB, BM_CLICK, 0, 0);
        for invalid in ["", "-1", "0", "1.2,3", "abc", "0,0000000001"] {
            set_text(window, USD_RUB_EDIT, invalid);
            assert!(read(window).is_err());
        }
        set_text(window, USD_RUB_EDIT, "80,25");
        show_rates(window, &crate::rates::Status::default());
        let saved = read(window).unwrap();
        populate(window, saved);
        assert_eq!(
            read(window).unwrap().manual.usd_rub.unwrap().decimal(),
            "80,25"
        );
        SendDlgItemMessageW(window, USD_RUB, BM_CLICK, 0, 0);
        assert!(read(window).unwrap().manual.usd_rub.is_none());
        DestroyWindow(window);
    }
}
#[test]
fn settings_form_round_trips_values_and_rejects_non_numeric_paste() {
    unsafe {
        let (window, _) = create_window().unwrap();
        populate(window, Settings::default());
        let shown = read(window).unwrap();
        assert!(shown.autostart);
        assert_eq!(shown.delay_ms, 300);
        assert_eq!(shown.hotkeys, crate::hotkeys::defaults());
        let mut custom = shown;
        custom.hotkeys[0] = None;
        custom.hotkeys[3] = Some("Ctrl+Shift+F11".parse().unwrap());
        populate(window, custom);
        SendDlgItemMessageW(window, HOTKEYS, BM_CLICK, 0, 0);
        toggle_diagnostics(window);
        assert!(diagnostics_selected(window));
        open_settings(window);
        assert!(!diagnostics_selected(window));
        assert_eq!(read(window).unwrap().hotkeys, custom.hotkeys);
        populate(
            window,
            Settings {
                autostart: false,
                delay_ms: 920,
                ..Default::default()
            },
        );
        let changed = read(window).unwrap();
        assert!(!changed.autostart);
        assert_eq!(changed.delay_ms, 920);
        set_text(window, DELAY, "500 мс");
        assert!(read(window).is_err());
        DestroyWindow(window);
    }
}

#[test]
fn shell_clicks_and_taskbar_changes_reach_the_main_loop() {
    unsafe {
        let (window, _) = create_window().unwrap();
        let mut msg = std::mem::zeroed();
        for click in [WM_LBUTTONUP, WM_RBUTTONUP] {
            SendMessageW(window, crate::tray::CALLBACK, 1, click as isize);
            assert_ne!(
                PeekMessageW(&mut msg, window, TRAY_CLICK, TRAY_CLICK, PM_REMOVE),
                0
            );
            assert_eq!(msg.lParam, click as isize);
        }
        for event in [
            RegisterWindowMessageW(w!("TaskbarCreated")),
            WM_DISPLAYCHANGE,
            WM_SETTINGCHANGE,
        ] {
            SendMessageW(window, event, 0, 0);
            assert_ne!(
                PeekMessageW(&mut msg, window, RESTORE_TRAY, RESTORE_TRAY, PM_REMOVE),
                0
            );
        }
        DestroyWindow(window);
    }
}
#[test]
fn title_bar_accepts_drag() {
    assert_eq!(title_hit(false), HTCAPTION as isize);
}

#[test]
fn close_button_accepts_click() {
    assert_eq!(title_hit(true), HTCLOSE as isize);
}

#[cfg(test)]
fn title_hit(close: bool) -> isize {
    unsafe {
        let (window, _) = create_window().unwrap();
        let mut bounds = std::mem::zeroed();
        let mut client = std::mem::zeroed();
        assert_ne!(GetWindowRect(window, &mut bounds), 0);
        assert_ne!(
            windows_sys::Win32::Graphics::Gdi::ClientToScreen(window, &mut client),
            0
        );
        let x = if close {
            bounds.right - (client.y - bounds.top) / 2
        } else {
            (bounds.left + bounds.right) / 2
        };
        let y = (bounds.top + client.y) / 2;
        let hit = SendMessageW(window, WM_NCHITTEST, 0, ((y << 16) | (x & 0xffff)) as isize);
        DestroyWindow(window);
        hit
    }
}

#[test]
fn caption_taskbar_and_about_use_the_executable_icon_at_monitor_scale() {
    use crate::icon::resource_and_size;
    unsafe {
        let (window, _) = create_window().unwrap();
        for dpi in [96, 120, 144, 168, 192, 96] {
            placement::MODEL_DPI.set(Some(dpi));
            SendMessageW(window, WM_MOVE, 0, 0);
            assert_eq!(layout::dpi(window), dpi as u32);
            // At 200% a short desktop may not fit the minimum 360 × 400 DIP client.
            let mut client = std::mem::zeroed();
            assert_ne!(GetClientRect(window, &mut client), 0);
            let scale = dpi.min(client.right * 96 / 360).min(client.bottom * 96 / 400);
            for (kind, size) in [(ICON_BIG, 32), (ICON_SMALL, 16)] {
                let icon = SendMessageW(window, WM_GETICON, kind as usize, 0) as HICON;
                assert_eq!(resource_and_size(icon), (1, (size * scale + 48) / 96));
            }
            let about = SendDlgItemMessageW(window, ROTOR, STM_GETICON, 0, 0) as HICON;
            assert_eq!(resource_and_size(about), (1, scale));
        }
        placement::MODEL_DPI.set(None);
        DestroyWindow(window);
    }
}

#[test]
fn minimizing_settings_keeps_a_taskbar_window_that_can_be_restored() {
    unsafe {
        let (window, _) = create_window().unwrap();
        assert_eq!(IsWindowVisible(window), 0);
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SendMessageW(window, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
        assert_ne!(IsWindow(window), 0);
        assert_ne!(IsWindowVisible(window), 0);
        assert_ne!(IsIconic(window), 0);
        crate::open_command(window, crate::Action::Open, false);
        assert_eq!(IsIconic(window), 0);
        DestroyWindow(window);
    }
}

#[test]
fn close_keeps_window_open_until_user_chooses() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        set_text(window, DELAY, "890");
        SendMessageW(window, WM_CLOSE, 0, 0);
        assert_ne!(IsWindowVisible(window), 0);
        assert_eq!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        SendMessageW(window, WM_COMMAND, IDCANCEL as usize, 0);
        assert_ne!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        assert_eq!(read(window).unwrap().delay_ms, 890);
        DestroyWindow(window);
    }
}

#[test]
fn closing_can_hide_or_request_exit() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SendMessageW(window, WM_CLOSE, 0, 0);
        SendDlgItemMessageW(window, TO_TRAY, BM_CLICK, 0, 0);
        assert_eq!(IsWindowVisible(window), 0);
        ShowWindow(window, SW_SHOWNOACTIVATE);
        assert_eq!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        SendMessageW(window, WM_CLOSE, 0, 0);
        SendDlgItemMessageW(window, QUIT, BM_CLICK, 0, 0);
        let mut msg = std::mem::zeroed();
        assert_ne!(PeekMessageW(&mut msg, window, EXIT, EXIT, PM_REMOVE), 0);
        DestroyWindow(window);
    }
}

#[test]
fn tray_exit_restores_a_hidden_draft_and_cancel_keeps_it_editable() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        set_text(window, DELAY, "615");
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        ShowWindow(window, SW_MINIMIZE);
        assert!(!choosing_close(window));
        ShowWindow(window, SW_RESTORE);
        SendMessageW(window, WM_CLOSE, 0, 0);
        SendDlgItemMessageW(window, TO_TRAY, BM_CLICK, 0, 0);
        assert_eq!(IsWindowVisible(window), 0);

        assert!(!request_exit(window));
        assert_ne!(IsWindowVisible(GetDlgItem(window, QUESTION)), 0);
        assert_eq!(
            label_text(window, QUESTION),
            "Сохранить изменения перед выходом?"
        );
        for (id, title) in [
            (SAVE_EXIT, "Сохранить и выйти"),
            (DISCARD_EXIT, "Выйти без сохранения"),
            (IDCANCEL, "Отмена"),
        ] {
            assert_ne!(IsWindowVisible(GetDlgItem(window, id)), 0);
            assert_eq!(label_text(window, id), title);
        }
        SendDlgItemMessageW(window, IDCANCEL, BM_CLICK, 0, 0);
        assert_ne!(IsWindowVisible(GetDlgItem(window, SAVINGS)), 0);
        assert_ne!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        SendDlgItemMessageW(window, GENERAL, BM_CLICK, 0, 0);
        assert_eq!(input(window, DELAY).as_deref(), Some("615"));
        DestroyWindow(window);
    }
}

#[test]
fn tray_exit_without_a_draft_does_not_open_settings() {
    unsafe {
        let (window, _) = create_window().unwrap();
        assert!(request_exit(window));
        assert_eq!(IsWindowVisible(window), 0);
        DestroyWindow(window);
    }
}

fn choose_exit(
    window: HWND,
    button: i32,
    dir: &std::path::Path,
    keys: Option<&mut crate::hotkeys::Hotkeys>,
) -> bool {
    unsafe {
        assert_ne!(IsWindowVisible(GetDlgItem(window, button)), 0);
        SendDlgItemMessageW(window, button, BM_CLICK, 0, 0);
        let mut msg = std::mem::zeroed();
        assert_ne!(PeekMessageW(&mut msg, window, EXIT, EXIT, PM_REMOVE), 0);
        handle_exit(window, msg.wParam, dir, keys)
    }
}

#[test]
fn a_second_click_on_quit_cannot_discard_the_draft() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        set_text(window, DELAY, "615");
        SendMessageW(window, WM_CLOSE, 0, 0);
        let bounds = control_bounds(window);
        let quit = bounds(QUIT);
        assert!(!choose_exit(window, QUIT, &std::env::temp_dir(), None));
        assert_ne!(IsWindowVisible(GetDlgItem(window, DISCARD_EXIT)), 0);
        let mut overlap = std::mem::zeroed();
        assert_eq!(IntersectRect(&mut overlap, &quit, &bounds(DISCARD_EXIT)), 0);
        DestroyWindow(window);
    }
}

#[test]
fn tray_exit_without_saving_keeps_the_applied_settings_after_restart() {
    let dir = std::env::temp_dir().join(format!("pricelens-discard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.txt"), "false\n745\n").unwrap();
    let previous = Settings::load(&dir).unwrap();
    unsafe {
        let (window, _) = create_window().unwrap();
        populate(window, previous);
        ShowWindow(window, SW_SHOWNOACTIVATE);
        set_text(window, DELAY, "0");
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        SendDlgItemMessageW(window, SAVINGS, BM_CLICK, 0, 0);
        assert!(!request_exit(window));
        assert!(choose_exit(window, DISCARD_EXIT, &dir, None));
        DestroyWindow(window);
    }
    let restored = Settings::load(&dir).unwrap();
    assert_eq!(restored.delay_ms, 745);
    assert_eq!(restored.tooltip, previous.tooltip);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tray_exit_saves_all_pages_only_after_correction_and_a_successful_retry() {
    use crate::hotkeys::{Action, Hotkeys};
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let dir = std::env::temp_dir().join(format!("pricelens-exit-{}", std::process::id()));
    let file = dir.join("settings.txt");
    let previous = Settings {
        delay_ms: 745,
        hotkeys: [Some("Ctrl+Alt+Shift+F3".parse().unwrap()), None, None, None],
        ..Default::default()
    };
    previous.apply(previous, &dir).unwrap();
    unsafe {
        let (window, _) = create_window().unwrap();
        populate(window, previous);
        let mut keys = Hotkeys::new(window);
        assert!(keys.apply(previous.hotkeys).is_empty());
        let save_exit = |keys: &mut Hotkeys| choose_exit(window, SAVE_EXIT, &dir, Some(keys));
        ShowWindow(window, SW_SHOW);
        let click = |id| {
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        };
        set_text(window, DELAY, "615");
        click(RATES);
        click(USD_RUB);
        set_text(window, USD_RUB_EDIT, "0");
        click(TOOLTIP);
        click(SAVINGS);
        click(HOTKEYS);
        click(shortcuts::rows().next().unwrap().key);
        with_modifiers(&[VK_CONTROL, VK_MENU, VK_SHIFT], || {
            raw_shortcut(window, VK_F4, false)
        });
        raw_shortcut(window, VK_F4, true);
        ShowWindow(window, SW_MINIMIZE);
        assert!(!request_exit(window));
        assert_eq!(IsIconic(window), 0);
        assert!(!save_exit(&mut keys));
        assert!(label_text(window, QUESTION).contains("USD → RUB"));
        click(IDCANCEL);
        assert_eq!(GetFocus(), GetDlgItem(window, USD_RUB_EDIT));
        assert_eq!(input(window, USD_RUB_EDIT).as_deref(), Some("0"));
        set_text(window, USD_RUB_EDIT, "81,5");

        // Keep the applied file readable while Windows prevents its replacement.
        let lock = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        assert!(!request_exit(window));
        assert!(!save_exit(&mut keys));
        assert!(label_text(window, QUESTION).contains("Не удалось сохранить"));
        click(IDCANCEL);
        assert_ne!(IsWindowVisible(GetDlgItem(window, USD_RUB_EDIT)), 0);
        assert_eq!(input(window, USD_RUB_EDIT).as_deref(), Some("81,5"));
        assert_eq!(Settings::load(&dir).unwrap().delay_ms, 745);
        let code = |key: u16| ((key as isize) << 16) | 7;
        assert_eq!(keys.action(1, code(VK_F3)), Some(Action::Toggle));
        assert_eq!(keys.action(1, code(VK_F4)), None);
        drop(lock);

        assert!(!request_exit(window));
        assert!(save_exit(&mut keys));
        assert_eq!(keys.action(1, code(VK_F4)), Some(Action::Toggle));
        drop(keys);
        DestroyWindow(window);
    }
    let restored = Settings::load(&dir).unwrap();
    assert_eq!(restored.delay_ms, 615);
    assert_eq!(restored.manual.usd_rub.unwrap().decimal(), "81,5");
    assert!(!restored.tooltip.savings);
    assert_eq!(
        restored.hotkeys[0].unwrap().to_string(),
        "Ctrl+Alt+Shift+F4"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn draft_actions_follow_edits_across_pages_and_restore_applied_values() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let actions = |visible| {
            for id in [SAVE, DISCARD] {
                assert_eq!(IsWindowVisible(GetDlgItem(window, id)) != 0, visible);
            }
        };
        let click = |id| {
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        };
        actions(false);
        click(STARTUP);
        actions(true);
        click(STARTUP);
        actions(false);
        set_text(window, DELAY, "650");
        click(TOOLTIP);
        click(SAVINGS);
        actions(true);
        click(DISCARD);
        actions(false);
        assert!(checked(window, TOOLTIP));
        assert_eq!(read(window).unwrap().delay_ms, 300);
        assert!(read(window).unwrap().tooltip.savings);
        click(SAVINGS);
        let next = read(window).unwrap();
        populate(window, next);
        actions(false);
        assert_ne!(IsWindowVisible(window), 0);
        click(SAVINGS);
        click(DISCARD);
        assert!(!read(window).unwrap().tooltip.savings);
        DestroyWindow(window);
    }
}

fn assert_label_fits(window: HWND, id: i32, dpi: i32) {
    unsafe {
        let label = GetDlgItem(window, id);
        assert_ne!(IsWindowVisible(label), 0);
        let mut area = std::mem::zeroed();
        GetClientRect(label, &mut area);
        let mut text: Vec<_> = label_text(window, id).encode_utf16().collect();
        let dc = GetDC(label);
        let old = SelectObject(dc, SendMessageW(label, WM_GETFONT, 0, 0) as HFONT);
        let mut needed = area;
        DrawTextW(
            dc,
            text.as_mut_ptr(),
            text.len() as i32,
            &mut needed,
            DT_WORDBREAK | DT_CALCRECT,
        );
        SelectObject(dc, old);
        ReleaseDC(label, dc);
        assert!(
            !text.is_empty() && needed.bottom <= area.bottom && needed.right <= area.right,
            "label {id} at {dpi}"
        );
    }
}

fn label_text(window: HWND, id: i32) -> String {
    let mut buf = [0; 512];
    let n = unsafe { GetDlgItemTextW(window, id, buf.as_mut_ptr(), 512) };
    String::from_utf16_lossy(&buf[..n as usize])
}

#[test]
fn narrow_diagnostics_show_both_the_full_region_and_magnified_pointer_pixels() {
    unsafe {
        let (window, _) = create_window().unwrap();
        toggle_diagnostics(window);
        let mut frame = pricelens::Frame {
            pixels: vec![0; 320 * 20],
            width: 320,
            pointer: (160, 10),
        };
        frame.pixels[10 * 320 + 160] = 255;
        begin_request(window, &frame, &frame, (500, 300));
        let screen = GetDC(window);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, 272, 110);
        let old = SelectObject(dc, bitmap);
        let mut item: windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT = std::mem::zeroed();
        item.hDC = dc;
        item.rcItem.right = 272;
        item.rcItem.bottom = 110;
        SendMessageW(
            window,
            WM_DRAWITEM,
            FRAGMENT as usize,
            (&raw mut item) as isize,
        );
        let overview = (0..55).any(|y| GetPixel(dc, 100, y) == 0xffd966);
        let zoom = (55..110).any(|y| {
            (132..140).any(|x| GetPixel(dc, x, y) == 0xffffff && GetPixel(dc, x + 1, y) == 0xffffff)
        });
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(window, screen);
        DestroyWindow(window);
        assert!(overview);
        assert!(zoom);
    }
}

#[test]
fn diagnostics_group_the_fragment_result_and_performance_in_reading_order() {
    unsafe {
        let (window, _) = create_window().unwrap();
        toggle_diagnostics(window);
        let mut bottom = i32::MIN;
        for (id, title, first) in [
            (REGION_GROUP, "Область распознавания", FRAGMENT),
            (RESULT_GROUP, "Результат", DETAILS),
            (PERFORMANCE_GROUP, "Производительность", RESOURCES),
        ] {
            assert_eq!(label_text(window, id), title);
            let heading = GetDlgItem(window, id);
            assert_ne!(IsWindowVisible(heading), 0);
            for child in [heading, GetDlgItem(window, first)] {
                let mut rect = std::mem::zeroed();
                GetWindowRect(child, &mut rect);
                assert!(rect.top >= bottom && rect.bottom > rect.top);
                bottom = rect.bottom;
            }
        }
        DestroyWindow(window);
    }
}

#[test]
fn diagnostics_clear_each_request_and_forget_late_results_after_switching_off() {
    unsafe {
        let (window, _) = create_window().unwrap();
        let toggle = || toggle_diagnostics(window);
        let details = || label_text(window, DETAILS);
        let frame = pricelens::Frame {
            pixels: vec![80; 30],
            width: 10,
            pointer: (3, 1),
        };
        let offer = pricelens::Offer::Single(pricelens::Reading {
            amount: pricelens::Amount {
                minor: 450,
                currency: pricelens::Currency::USD,
            },
            warning: Some(pricelens::Warning::FaintDigit),
        });
        assert!(!diagnostics_selected(window));
        toggle();
        assert!(diagnostics_selected(window));
        begin_request(window, &frame, &frame, (-100, 25));
        assert!(label_text(window, BOUNDS).contains("(-103, 24) — (-94, 26)"));
        finish_request(window, "4.5O", Some(&offer));
        assert!(details().contains("4.5O"));
        assert!(details().contains("USD"));
        assert!(details().contains("бледная цифра"));
        begin_request(window, &frame, &frame, (12, 30));
        assert!(!details().contains("4.5O"));
        finish_request(window, "abc", None);
        assert!(details().contains("abc"));
        assert!(!details().contains("USD"));
        toggle();
        assert!(!diagnostics_selected(window));
        assert!(details().is_empty());
        toggle();
        finish_request(window, "late", Some(&offer));
        assert!(!details().contains("late"));
        DestroyWindow(window);
    }
}

#[path = "../render.rs"]
mod render;

#[test]
fn diagnostics_keep_an_ocr_reading_on_the_taskbar_until_hidden_in_tray() {
    let (pixels, width) = render::render("5,99 USD", 18).unwrap();
    let frame = pricelens::Frame {
        pixels,
        width,
        pointer: (12, 14),
    };
    let mut session = pricelens::OcrSession::default();
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SendDlgItemMessageW(window, DIAGNOSTICS, BM_CLICK, 0, 0);
        let mut recognize = |frame: &pricelens::Frame| {
            let timing = start_capture().unwrap();
            let region = frame.price_region().unwrap();
            record_capture(timing);
            begin_request(window, frame, &region, (375, 268));
            let (offer, report) = session.measure(frame, monitor_request().unwrap());
            let report = report.unwrap();
            take_capture()
                .unwrap()
                .finish(window, timing.instant, &report, None);
            let text = report.text.join(" · ");
            assert!(!text.is_empty());
            finish_request(window, &text, offer.as_ref());
            SendMessageW(window, WM_TIMER, 1, 0);
            text
        };
        let text = recognize(&frame);
        let image = GetDlgItem(window, FRAGMENT);
        assert_ne!(IsWindowVisible(image), 0);
        UpdateWindow(image);
        let shown = label_text(window, DETAILS);
        assert!(shown.contains("5.99 USD"));
        assert!(shown.contains(&text));
        SendMessageW(window, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
        assert_ne!(IsIconic(window), 0);
        recognize(&metrics::price((32, 15)));
        crate::open_command(window, crate::Action::Open, false);
        assert!(label_text(window, DETAILS).contains("KZT"));
        assert!(label_text(window, RESOURCES).contains("Распознаваний 2"));
        SendMessageW(window, WM_COMMAND, TO_TRAY as usize, 0);
        assert_eq!(IsWindowVisible(window), 0);
        assert!(start_capture().is_none());
        crate::open_command(window, crate::Action::Open, false);
        assert_ne!(IsWindowVisible(GetDlgItem(window, DETAILS)), 0);
        assert!(start_capture().is_some());
        assert_eq!(GetWindowTextLengthW(GetDlgItem(window, DETAILS)), 0);
        SendMessageW(window, WM_COMMAND, TO_TRAY as usize, 0);
        crate::open_command(window, crate::Action::Diagnostics, true);
        assert_ne!(IsWindowVisible(GetDlgItem(window, DETAILS)), 0);
        assert!(label_text(window, RESOURCES).contains("Распознаваний 0"));
        DestroyWindow(window);
    }
}

#[test]
fn diagnostics_monitor_stops_on_close_and_restarts_without_history() {
    unsafe {
        let (window, _) = create_window().unwrap();
        let toggle = || toggle_diagnostics(window);
        let sample = || SendMessageW(window, WM_TIMER, 1, 0);
        let resources = || label_text(window, RESOURCES);
        toggle();
        sample();
        assert!(resources().contains("CPU"));
        assert!(resources().contains("МиБ"));
        assert!(resources().contains("Модель"));
        let timing = start_capture().unwrap();
        let start = timing.instant;
        record_capture(timing);
        let session = monitor_request().unwrap();
        take_capture().unwrap().finish(
            window,
            start - std::time::Duration::from_millis(300),
            &Default::default(),
            Some(start + std::time::Duration::from_millis(80)),
        );
        assert!(label_text(window, TIMINGS).contains("До подсказки 380.0 мс"));
        assert!(label_text(window, TIMINGS).contains("После задержки 80.0 мс"));
        assert!(label_text(window, TIMINGS).contains("CPU запроса"));
        assert!(label_text(window, TIMINGS).contains("Без запуска OCR"));
        assert_label_fits(window, TIMINGS, layout::dpi(window) as i32);
        for dpi in [96, 120, 144, 168, 192, 96] {
            placement::MODEL_DPI.set(Some(dpi));
            SendMessageW(window, WM_MOVE, 0, 0);
            assert_label_fits(window, TIMINGS, dpi);
            assert_label_fits(window, RESOURCES, dpi);
        }
        placement::MODEL_DPI.set(None);
        sample();
        assert!(resources().contains("Распознаваний 1"));
        record_capture(start_capture().unwrap());
        let late = take_capture().unwrap();
        SendDlgItemMessageW(window, GENERAL, BM_CLICK, 0, 0);
        sample();
        assert!(resources().is_empty());
        assert!(monitor_request().is_none());
        toggle();
        assert!(take_capture().is_none());
        late.finish(window, start, &Default::default(), None);
        assert!(label_text(window, TIMINGS).is_empty());
        assert!(!session.load(std::sync::atomic::Ordering::Relaxed));
        assert!(resources().contains("Распознаваний 0"));
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SendMessageW(window, WM_CLOSE, 0, 0);
        sample();
        assert!(resources().is_empty());
        SendMessageW(window, WM_COMMAND, IDCANCEL as usize, 0);
        assert!(resources().contains("Распознаваний 0"));
        DestroyWindow(window);
    }
}

#[test]
fn monitored_ocr_distinguishes_reload_from_repeated_reading() {
    let (pixels, width) = render::render("5,99 USD", 18).unwrap();
    let frame = pricelens::Frame {
        pixels,
        width,
        pointer: (12, 14),
    };
    let mut session = pricelens::OcrSession::default();
    let active = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let read = |s: &mut pricelens::OcrSession| s.measure(&frame, active.clone()).1.unwrap();
    let first = read(&mut session);
    assert!(first.run == pricelens::OcrRun::First && !first.loading.is_zero());
    assert!(!first.preparation.is_zero() && !first.ocr.is_zero());
    let repeat = read(&mut session);
    assert!(repeat.run == pricelens::OcrRun::Repeat && repeat.loading.is_zero());
    session.unload();
    assert!(read(&mut session).run == pricelens::OcrRun::First);
    active.store(false, std::sync::atomic::Ordering::Relaxed);
    let (offer, report) = session.measure(&frame, active);
    assert!(offer.is_some() && report.is_none());
}

#[test]
fn every_section_is_one_click_away_and_keeps_its_commands() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let pages = [
            (GENERAL, "Основные", STARTUP),
            (RATES, "Курсы валют", UPDATE),
            (TOOLTIP, "Подсказка", PREVIEW),
            (HOTKEYS, "Горячие клавиши", KEY_HELP),
            (DIAGNOSTICS, "Диагностика", FRAGMENT),
            (ABOUT, "О программе", INFO),
        ];
        let visible = |id| IsWindowVisible(GetDlgItem(window, id)) != 0;
        let click = |id| {
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        };
        assert!(checked(window, GENERAL));
        set_text(window, DELAY, "615");
        for (from, _, _) in pages {
            for (to, _, _) in pages {
                click(from);
                click(to);
                for (id, name, control) in pages {
                    assert!(
                        visible(id) && is_action_button(GetDlgItem(window, id)),
                        "{name}"
                    );
                    assert!(label_text(window, id).contains(name));
                    assert_eq!(checked(window, id), id == to);
                    assert_eq!(visible(control), id == to);
                }
                assert!(visible(SAVE) && visible(STATUS) && visible(RATE_STATUS));
            }
        }
        let available = |id| {
            visible(id)
                && windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(GetDlgItem(
                    window, id,
                )) != 0
        };
        click(GENERAL);
        assert!(available(STARTUP) && available(DELAY));
        click(RATES);
        assert!(available(UPDATE));
        for (check, edit, _, _) in PAIRS {
            assert!(available(check));
            assert!(!visible(edit));
            click(check);
            assert!(available(edit));
            click(check);
            assert!(!visible(edit));
        }
        click(UPDATE);
        let mut msg = std::mem::zeroed();
        assert_ne!(
            PeekMessageW(&mut msg, window, REFRESH, REFRESH, PM_REMOVE),
            0
        );
        click(TOOLTIP);
        assert!(
            [FONT, THEME, TRANSPARENCY, POSITION, PRECISION, SAVINGS]
                .into_iter()
                .all(available)
        );
        click(HOTKEYS);
        for row in shortcuts::rows() {
            assert!(available(row.disable) && available(row.reset) && available(row.key));
        }
        assert!(available(SAVE));
        click(SAVE);
        assert_ne!(PeekMessageW(&mut msg, window, APPLY, APPLY, PM_REMOVE), 0);
        click(DIAGNOSTICS);
        assert!(available(STOP_DIAGNOSTICS));
        click(STOP_DIAGNOSTICS);
        assert!(!diagnostics_selected(window) && visible(STARTUP));
        assert_eq!(read(window).unwrap().delay_ms, 615);
        DestroyWindow(window);
    }
}

#[test]
fn about_identifies_the_build_and_explains_local_processing() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SendDlgItemMessageW(window, ABOUT, BM_CLICK, 0, 0);
        let info = label_text(window, INFO);
        for term in [
            concat!("PriceLens ", env!("CARGO_PKG_VERSION")),
            "Steam",
            "локально",
            "Казахстана",
            "Банк России",
            "Rust",
            "Win32",
            "Tesseract",
        ] {
            assert!(info.contains(term), "{term}");
        }
        for id in [ROTOR, INFO, REPOSITORY] {
            assert_ne!(IsWindowVisible(GetDlgItem(window, id)), 0);
        }
        assert_ne!(SendDlgItemMessageW(window, ROTOR, STM_GETICON, 0, 0), 0);
        assert!(is_action_button(GetDlgItem(window, REPOSITORY)));
        assert!(label_text(window, REPOSITORY).contains("github.com/serega-ui/PriceLens"));
        DestroyWindow(window);
    }
}

#[test]
fn status_lines_follow_steam_pause_and_rate_failures_on_every_page() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        for id in [GENERAL, RATES, TOOLTIP, HOTKEYS, DIAGNOSTICS, ABOUT] {
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
            set_recognition(window, false);
            assert!(label_text(window, RECOGNITION_STATUS).contains("на паузе"));
            show_status(window, steam::Status::Stopped);
            assert!(label_text(window, STATUS).contains("Steam не запущен"));
            assert!(label_text(window, RECOGNITION_STATUS).contains("на паузе"));
            for (updated, expected) in [(0, "сбой обновления"), (3, "Курсы 0/3")]
            {
                show_rates(
                    window,
                    &crate::rates::Status {
                        updated: Some(updated),
                        ..Default::default()
                    },
                );
                assert!(label_text(window, RATE_STATUS).contains(expected));
            }
            set_recognition(window, true);
            SendMessageW(window, WM_TIMER, 1, 0);
            assert!(label_text(window, RECOGNITION_STATUS).contains("Распознавание включено"));
            assert!(label_text(window, STATUS).contains("Steam"));
            show_status(window, steam::Status::Running);
            assert_eq!(label_text(window, STATUS), "Steam запущен");
        }
        DestroyWindow(window);
    }
}

fn control_bounds(window: HWND) -> impl Fn(i32) -> RECT {
    move |id| unsafe {
        let mut r = std::mem::zeroed();
        GetWindowRect(GetDlgItem(window, id), &mut r);
        r
    }
}

fn focus_delay_draft(window: HWND) -> HWND {
    unsafe {
        set_text(window, DELAY, "615");
        let edit = GetDlgItem(window, DELAY);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(edit);
        edit
    }
}

fn assert_delay_draft(window: HWND, page: i32, focus: HWND) {
    assert_eq!(
        unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() },
        focus
    );
    assert!(checked(window, page));
    assert_eq!(read(window).unwrap().delay_ms, 615);
}

#[test]
fn narrow_and_maximized_settings_follow_display_scale_without_losing_the_draft() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        SetWindowPos(window, null_mut(), 0, 0, 1, 1, SWP_NOMOVE | SWP_NOZORDER);
        let mut original = std::mem::zeroed();
        GetWindowRect(window, &mut original);
        for width in [0, 560, 1020, i32::MAX] {
            let maximized = width == i32::MAX;
            if maximized {
                ShowWindow(window, SW_MAXIMIZE);
            } else if width > 0 {
                let dpi = layout::dpi(window) as i32;
                SetWindowPos(
                    window,
                    null_mut(),
                    0,
                    0,
                    width * dpi / 96,
                    710 * dpi / 96,
                    SWP_NOMOVE | SWP_NOZORDER,
                );
                GetWindowRect(window, &mut original);
            }
            let edit = focus_delay_draft(window);
            for dpi in [96, 120, 144, 168, 192, 96] {
                placement::MODEL_DPI.set(Some(dpi));
                SendMessageW(window, WM_MOVE, 0, 0);
                assert_delay_draft(window, GENERAL, edit);
                for id in [
                    GENERAL,
                    RATES,
                    TOOLTIP,
                    HOTKEYS,
                    DIAGNOSTICS,
                    ABOUT,
                    DISCARD,
                    SAVE,
                    help::button(DELAY),
                ] {
                    let child = GetDlgItem(window, id);
                    let mut r = std::mem::zeroed();
                    GetWindowRect(child, &mut r);
                    let mut pt = windows_sys::Win32::Foundation::POINT {
                        x: (r.left + r.right) / 2,
                        y: (r.top + r.bottom) / 2,
                    };
                    ScreenToClient(window, &mut pt);
                    assert_eq!(
                        ChildWindowFromPointEx(window, pt, CWP_SKIPINVISIBLE),
                        child,
                        "{id} at {dpi}, width {width}"
                    );
                }
                assert_eq!(IsZoomed(window) != 0, maximized);
                for id in [
                    HEADING,
                    DELAY_LABEL,
                    STARTUP_LABEL,
                    RECOGNITION_LABEL,
                    WINDOW_THEME_LABEL,
                ] {
                    assert_label_fits(window, id, dpi);
                }
                let mut field = std::mem::zeroed();
                GetWindowRect(edit, &mut field);
                let mut origin = std::mem::zeroed();
                ClientToScreen(window, &mut origin);
                let point = windows_sys::Win32::Foundation::POINT {
                    x: (field.left + field.right) / 2 - origin.x,
                    y: (field.top + field.bottom) / 2 - origin.y,
                };
                assert_eq!(
                    ChildWindowFromPointEx(window, point, CWP_SKIPINVISIBLE),
                    edit
                );
                let mut client = std::mem::zeroed();
                GetClientRect(window, &mut client);
                if client.right >= 850 * dpi / 96 && client.bottom >= 440 * dpi / 96 {
                    assert!((field.right - field.left - 160 * dpi / 96).abs() <= 1);
                }
            }
            placement::MODEL_DPI.set(None);
            SendMessageW(window, WM_MOVE, 0, 0);
            if !maximized {
                let mut restored = std::mem::zeroed();
                GetWindowRect(window, &mut restored);
                assert_eq!(
                    restored.right - restored.left,
                    original.right - original.left
                );
            }
        }
        DestroyWindow(window);
    }
}

#[test]
#[ignore = "requires two adjacent monitors at 125% (left) and 100% (right)"]
fn moving_settings_across_real_displays_preserves_edit_and_size() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    unsafe {
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(
            MonitorFromPoint(std::mem::zeroed(), MONITOR_DEFAULTTOPRIMARY),
            &mut info,
        );
        let edge = info.rcMonitor.right;
        let top = info.rcMonitor.bottom / 3;
        let (window, _) = create_at(Some((
            RECT {
                left: edge - 1600,
                top,
                right: edge - 399,
                bottom: top + 721,
            },
            false,
        )))
        .unwrap();
        ShowWindow(window, SW_SHOW);
        set_text(window, DELAY, "615");
        let bounds = |hwnd| {
            let mut r = std::mem::zeroed();
            GetWindowRect(hwnd, &mut r);
            r
        };
        let width = |hwnd| bounds(hwnd).right - bounds(hwnd).left;
        let original = width(window);

        assert_eq!(GetDpiForWindow(window), 120);
        for (page, control) in [
            (GENERAL, DELAY),
            (RATES, UPDATE),
            (TOOLTIP, SAVINGS),
            (HOTKEYS, shortcuts::rows().next().unwrap().reset),
            (DIAGNOSTICS, STOP_DIAGNOSTICS),
            (ABOUT, REPOSITORY),
        ] {
            SendDlgItemMessageW(window, page, BM_CLICK, 0, 0);
            let focus = GetDlgItem(window, control);
            assert_ne!(IsWindowVisible(focus), 0);
            let extent = || {
                let r = bounds(focus);
                if page == GENERAL {
                    r.right - r.left
                } else {
                    r.bottom - r.top
                }
            };
            SetFocus(focus);
            let initial = extent();
            assert!(initial > 0);
            SendMessageW(window, WM_ENTERSIZEMOVE, 0, 0);
            for _ in 0..3 {
                for (center, dpi) in [
                    (edge - 1, 120),
                    (edge + 100, 96),
                    (edge, 96),
                    (edge - 100, 120),
                ] {
                    let mut proposed = bounds(window);
                    OffsetRect(
                        &mut proposed,
                        center - width(window) / 2 - bounds(window).left,
                        top - bounds(window).top,
                    );
                    SendMessageW(window, WM_MOVING, 0, (&mut proposed as *mut RECT) as isize);
                    let expected = (initial * dpi + 60) / 120;
                    assert!((extent() - expected).abs() <= 1, "{page} at {dpi} DPI");

                    SetWindowPos(
                        window,
                        null_mut(),
                        proposed.left,
                        proposed.top,
                        proposed.right - proposed.left,
                        proposed.bottom - proposed.top,
                        SWP_NOZORDER,
                    );
                    assert_delay_draft(window, page, focus);
                    assert!((extent() - expected).abs() <= 1, "{page} at {dpi} DPI");
                }
                assert_eq!(width(window), original);
            }
            SendMessageW(window, WM_EXITSIZEMOVE, 0, 0);
        }
        DestroyWindow(window);
        SetThreadDpiAwarenessContext(previous);
    }
}

#[test]
fn wheel_at_page_limits_keeps_the_painted_page() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        let wheel = |delta: i32| {
            RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
            for _ in 0..10 {
                SendMessageW(window, WM_MOUSEWHEEL, (delta as usize) << 16, 0);
            }
            for id in [FONT, TRANSPARENCY, FONT_LABEL, GENERAL, STATUS, PREVIEW] {
                assert_eq!(
                    GetUpdateRect(GetDlgItem(window, id), null_mut(), 0),
                    0,
                    "control {id}"
                );
            }
        };
        SetWindowPos(window, null_mut(), 0, 0, 1, 1, SWP_NOMOVE | SWP_NOZORDER);
        assert_ne!(IsWindowVisible(GetDlgItem(window, SCROLL)), 0);
        wheel(120);
        SendMessageW(window, WM_VSCROLL, SB_BOTTOM as usize, 0);
        wheel(-120);
        SetWindowPos(
            window,
            null_mut(),
            0,
            0,
            1600,
            1600,
            SWP_NOMOVE | SWP_NOZORDER,
        );
        assert_eq!(IsWindowVisible(GetDlgItem(window, SCROLL)), 0);
        wheel(-120);
        wheel(120);
        DestroyWindow(window);
    }
}

#[test]
fn dark_sliders_never_erase_to_a_light_system_background() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
        for id in [FONT, TRANSPARENCY] {
            let child = GetDlgItem(window, id);
            let dc = GetDC(child);
            let background = GetPixel(dc, 5, 3);
            SendMessageW(child, WM_ERASEBKGND, dc as usize, 0);
            let erased = GetPixel(dc, 5, 3);
            ReleaseDC(child, dc);
            assert_eq!(background, 0x262120);
            assert_eq!(erased, background);
        }
        DestroyWindow(window);
    }
}

#[test]
fn scrolling_repaints_only_the_page_and_keeps_the_draft() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        // GetPixel cannot sample controls below the desktop after Windows cascades test windows.
        SetWindowPos(window, null_mut(), 0, 0, 1, 1, SWP_NOACTIVATE | SWP_NOZORDER);
        set_text(window, DELAY, "615");
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        let bounds = control_bounds(window);
        let top = bounds(FONT).top;
        RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
        SendMessageW(window, WM_MOUSEWHEEL, (-120i32 as usize) << 16, 0);
        assert!(bounds(FONT).top < top);
        for id in [
            ABOUT,
            SAVE,
            DISCARD,
            DRAFT,
            STATUS,
            RATE_STATUS,
            RECOGNITION_STATUS,
        ] {
            assert_eq!(
                GetUpdateRect(GetDlgItem(window, id), null_mut(), 0),
                0,
                "control {id}"
            );
        }
        assert_eq!(read(window).unwrap().delay_ms, 615);
        DestroyWindow(window);
    }
}

#[test]
fn switching_sections_leaves_unrelated_navigation_and_status_painted() {
    for dpi in [96, 120, 144] {
        placement::MODEL_DPI.set(Some(dpi));
        for theme in [WindowTheme::Light, WindowTheme::Dark] {
            for animate in [false, true] {
                appearance::WINDOWS.set(Some((false, animate)));
                check_page_transitions(theme);
            }
        }
    }
    placement::MODEL_DPI.set(None);
    appearance::WINDOWS.set(None);
}

fn assert_frame_background(window: HWND, id: i32, theme: WindowTheme) {
    unsafe {
        let child = GetDlgItem(window, id);
        let dc = GetDC(child);
        let color = GetPixel(dc, 5, 3);
        ReleaseDC(child, dc);
        let expected = if theme == WindowTheme::Dark {
            0x262120
        } else {
            0xf8f4f2
        };
        assert_eq!(color, expected, "control {id} in {theme:?}");
    }
}

fn check_page_transitions(theme: WindowTheme) {
    unsafe {
        let (window, _) = create_window().unwrap();
        populate(
            window,
            Settings {
                window_theme: theme,
                ..Settings::default()
            },
        );
        ShowWindow(window, SW_SHOWNOACTIVATE);
        // GetPixel cannot sample controls below the desktop after Windows cascades test windows.
        SetWindowPos(window, null_mut(), 0, 0, 1, 1, SWP_NOACTIVATE | SWP_NOZORDER);
        set_text(window, DELAY, "615");
        let bounds = control_bounds(window);
        let positions = SECTIONS.map(|(id, _)| (id, bounds(id)));
        let mut previous = GENERAL;
        for &(page, _) in SECTIONS.iter().cycle().skip(1).take(SECTIONS.len()) {
            // Keep the UI thread responsive during repeated DPI and theme checks.
            // Windows can replace a hung window with a ghost that has no readable DC.
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
            RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
            SendDlgItemMessageW(window, page, BM_CLICK, 0, 0);
            SendMessageW(window, WM_TIMER, appearance::TIMER, 0);
            assert!(checked(window, page));
            for (id, before) in positions {
                let after = bounds(id);
                assert_eq!((after.left, after.top), (before.left, before.top));
                if id != page && id != previous {
                    assert_eq!(
                        GetUpdateRect(GetDlgItem(window, id), null_mut(), 0),
                        0,
                        "control {id}"
                    );
                }
            }
            assert_eq!(
                GetUpdateRect(GetDlgItem(window, STATUS), null_mut(), 0),
                0,
                "status on {page}, {theme:?}"
            );
            RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
            if page == TOOLTIP {
                let heading = GetDlgItem(window, HEADING);
                let dc = GetDC(heading);
                let mut area = std::mem::zeroed();
                GetClientRect(heading, &mut area);
                let visible_text = (0..area.right.min(160)).any(|x| {
                    let color = GetPixel(dc, x, area.bottom / 2);
                    match theme {
                        WindowTheme::Dark => color != CLR_INVALID && color & 255 > 155,
                        _ => color & 255 < 120,
                    }
                });
                ReleaseDC(heading, dc);
                assert!(visible_text, "heading on the first frame in {theme:?}");
            }
            for delta in [-120i32, 120] {
                SendMessageW(window, WM_MOUSEWHEEL, (delta as usize) << 16, 0);
                SendMessageW(window, WM_TIMER, appearance::TIMER, 0);
                RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
                assert_frame_background(window, RATE_STATUS, theme);
                if page == TOOLTIP {
                    assert_frame_background(window, FONT, theme);
                }
            }
            assert_eq!(read(window).unwrap().delay_ms, 615);
            previous = page;
        }
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
        SendDlgItemMessageW(window, DISCARD, BM_CLICK, 0, 0);
        SendMessageW(window, WM_TIMER, appearance::TIMER, 0);
        RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
        assert_frame_background(window, FONT, theme);
        assert_frame_background(window, RATE_STATUS, theme);
        assert_eq!(read(window).unwrap().delay_ms, 300);
        assert_eq!(read(window).unwrap().window_theme, theme);
        DestroyWindow(window);
    }
}

#[test]
fn discard_on_each_page_restores_settings_without_flashing_the_frame() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        for (page, _) in SECTIONS {
            SendDlgItemMessageW(window, GENERAL, BM_CLICK, 0, 0);
            set_text(window, DELAY, "615");
            SendDlgItemMessageW(window, page, BM_CLICK, 0, 0);
            RedrawWindow(window, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
            SendDlgItemMessageW(window, DISCARD, BM_CLICK, 0, 0);
            assert!(checked(window, page));
            assert_eq!(read(window).unwrap().delay_ms, 300);
            assert_eq!(IsWindowVisible(GetDlgItem(window, DISCARD)), 0);
            for id in [STATUS, RATE_STATUS, RECOGNITION_STATUS, ABOUT, GENERAL] {
                if id != page {
                    assert_eq!(
                        GetUpdateRect(GetDlgItem(window, id), null_mut(), 0),
                        0,
                        "page {page}, control {id}"
                    );
                }
            }
        }
        DestroyWindow(window);
    }
}

#[test]
fn resizing_and_scrolling_keep_navigation_status_and_draft() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        set_text(window, DELAY, "615");
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        let bounds = control_bounds(window);
        SetWindowPos(window, null_mut(), 0, 0, 1, 1, SWP_NOMOVE | SWP_NOZORDER);
        let mut client = std::mem::zeroed();
        GetClientRect(window, &mut client);
        let mut origin = std::mem::zeroed();
        ClientToScreen(window, &mut origin);
        assert!(bounds(RATE_STATUS).bottom <= client.bottom + origin.y);
        assert!(bounds(PREVIEW).top >= bounds(SAVINGS).bottom);
        SendMessageW(window, WM_VSCROLL, SB_BOTTOM as usize, 0);
        assert!(bounds(PREVIEW).bottom <= bounds(STATUS).top);
        assert!(bounds(ABOUT).bottom <= bounds(SAVE).top);
        assert!(bounds(SAVE).bottom <= bounds(STATUS).top);
        ShowWindow(window, SW_MAXIMIZE);
        assert_ne!(IsZoomed(window), 0);
        GetClientRect(window, &mut client);
        origin = std::mem::zeroed();
        ClientToScreen(window, &mut origin);
        assert!(bounds(PREVIEW).right <= origin.x + client.right);
        ShowWindow(window, SW_RESTORE);
        assert!(checked(window, TOOLTIP));
        assert_eq!(read(window).unwrap().delay_ms, 615);
        DestroyWindow(window);
    }
}

#[test]
fn minimum_window_scrolls_to_actions_on_each_page() {
    for dpi in [96, 120, 144, 168, 192] {
        placement::MODEL_DPI.set(Some(dpi));
        check_minimum_window_actions(dpi);
        placement::MODEL_DPI.set(None);
    }
}

fn check_minimum_window_actions(dpi: i32) {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        SetWindowPos(window, null_mut(), 0, 0, 1, 1, SWP_NOMOVE | SWP_NOZORDER);
        assert_eq!(layout::dpi(window), dpi as u32);
        let mut origin = std::mem::zeroed();
        ClientToScreen(window, &mut origin);
        let mut client = std::mem::zeroed();
        GetClientRect(window, &mut client);
        set_text(window, DELAY, "600");
        let accessible = |id| {
            let child = GetDlgItem(window, id);
            let mut r = std::mem::zeroed();
            GetWindowRect(child, &mut r);
            let mut footer = std::mem::zeroed();
            GetWindowRect(GetDlgItem(window, STATUS), &mut footer);
            IsWindowVisible(child) != 0
                && r.left >= origin.x
                && r.right <= origin.x + client.right
                && r.top >= origin.y
                && r.bottom <= footer.top
                && r.bottom > r.top
                && ChildWindowFromPointEx(
                    window,
                    windows_sys::Win32::Foundation::POINT {
                        x: (r.left + r.right) / 2 - origin.x,
                        y: (r.top + r.bottom) / 2 - origin.y,
                    },
                    CWP_SKIPINVISIBLE,
                ) == child
        };
        for (page, action) in [
            (GENERAL, DELAY),
            (RATES, USD_RUB),
            (TOOLTIP, SAVINGS),
            (HOTKEYS, shortcuts::rows().last().unwrap().reset),
            (DIAGNOSTICS, STOP_DIAGNOSTICS),
            (ABOUT, REPOSITORY),
        ] {
            SendDlgItemMessageW(window, page, BM_CLICK, 0, 0);
            for _ in 0..15 {
                if accessible(action) {
                    break;
                }
                SendMessageW(window, WM_MOUSEWHEEL, (-120i32 as usize) << 16, 0);
            }
            assert!(
                accessible(action),
                "page {page}, action {action} at {dpi} DPI"
            );
            assert!(accessible(SAVE) && accessible(DISCARD));
            assert!(SECTIONS.iter().all(|&(id, _)| accessible(id)));
        }
        DestroyWindow(window);
    }
}

#[test]
fn restarting_maximized_into_diagnostics_keeps_focus_and_restores_normal_size() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    unsafe {
        let dir = std::env::temp_dir().join(format!("pricelens-window-{}", std::process::id()));
        let (first, _) = create_window().unwrap();
        ShowWindow(first, SW_SHOW);
        SetWindowPos(first, null_mut(), 0, 0, 1, 1, SWP_NOMOVE | SWP_NOZORDER);
        let mut before = std::mem::zeroed();
        GetWindowRect(first, &mut before);
        ShowWindow(first, SW_MAXIMIZE);
        placement::save(first, &dir);
        assert!(placement::load(&dir).unwrap().1);
        ShowWindow(first, SW_MINIMIZE);
        placement::save(first, &dir);
        DestroyWindow(first);
        let (prices, _) = create_window().unwrap();
        ShowWindow(prices, SW_SHOW);
        let (second, _) = create_at(placement::load(&dir)).unwrap();
        assert_eq!(IsWindowVisible(second), 0);
        toggle_diagnostics(second);
        assert_ne!(IsZoomed(second), 0);
        assert_eq!(GetActiveWindow(), prices);
        ShowWindow(second, SW_RESTORE);
        let mut after = std::mem::zeroed();
        GetWindowRect(second, &mut after);
        assert_eq!(
            (after.right - after.left, after.bottom - after.top),
            (before.right - before.left, before.bottom - before.top)
        );
        DestroyWindow(second);
        DestroyWindow(prices);
        std::fs::remove_file(dir.join("window.txt")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

#[test]
fn applying_reveals_invalid_fields_without_losing_other_pages() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let click = |id| {
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        };
        click(STARTUP);
        set_text(window, DELAY, "60001");
        click(RATES);
        click(USD_RUB);
        set_text(window, USD_RUB_EDIT, "-3");
        click(ABOUT);
        assert!(read(window).err().unwrap().contains("60 000"));
        assert!(checked(window, GENERAL));
        set_text(window, DELAY, "60000");
        show_rates(window, &crate::rates::Status::default());
        assert!(read(window).err().unwrap().contains("USD → RUB"));
        assert!(checked(window, RATES));
        assert_eq!(input(window, USD_RUB_EDIT).unwrap(), "-3");
        set_text(window, USD_RUB_EDIT, "85");
        let next = read(window).unwrap();
        assert_eq!(next.delay_ms, 60000);
        assert!(!next.autostart);
        DestroyWindow(window);
    }
}

#[test]
fn recognition_command_leaves_the_draft_and_effective_rates_intact() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        set_text(window, DELAY, "0");
        SendDlgItemMessageW(window, RECOGNITION, BM_CLICK, 0, 0);
        let mut msg = std::mem::zeroed();
        assert_ne!(PeekMessageW(&mut msg, window, TOGGLE, TOGGLE, PM_REMOVE), 0);
        assert_eq!(PeekMessageW(&mut msg, window, APPLY, APPLY, PM_REMOVE), 0);
        set_recognition(window, false);
        assert!(label_text(window, RECOGNITION).contains("Возобновить"));
        let mut status = crate::rates::Status {
            updated: Some(0),
            ..Default::default()
        };
        status.rates.usd_rub = Rate::manual("80");
        show_rates(window, &status);
        assert!(label_text(window, RATE_STATUS).contains("1/3"));
        assert_eq!(input(window, DELAY).unwrap(), "0");
        SendDlgItemMessageW(window, DISCARD, BM_CLICK, 0, 0);
        assert!(label_text(window, RECOGNITION_STATUS).contains("на паузе"));
        set_recognition(window, true);
        assert!(label_text(window, RECOGNITION).contains("Приостановить"));
        assert_eq!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        DestroyWindow(window);
    }
}

#[test]
fn tooltip_controls_preview_reset_and_discard_a_draft() {
    use windows_sys::Win32::UI::Controls::TBM_SETPOS;
    unsafe {
        let (window, _) = create_window().unwrap();
        let initial = Settings::default();
        populate(window, initial);
        let click = |id| {
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        };
        click(TOOLTIP);
        for id in [EXAMPLE, CURRENCY] {
            SendDlgItemMessageW(window, id, CB_SETCURSEL, 1, 0);
            SendMessageW(
                window,
                WM_COMMAND,
                id as usize | ((CBN_SELCHANGE as usize) << 16),
                0,
            );
        }
        assert!(!has_changes(window));
        set_text(window, DELAY, "615");
        for (index, alpha) in [0, 6, 10, 20, 30].into_iter().enumerate() {
            let font = if index == 0 { 13 } else { 19 };
            for (id, pos) in [(FONT, font), (TRANSPARENCY, index as isize)] {
                SendDlgItemMessageW(window, id, TBM_SETPOS, 1, pos);
                SendMessageW(window, WM_HSCROLL, 0, GetDlgItem(window, id) as isize);
            }
            SendDlgItemMessageW(window, PRECISION, CB_SETCURSEL, index, 0);
            let style = read(window).unwrap().tooltip;
            assert_eq!(
                (style.font, style.transparency, style.precision),
                (font as u8, alpha, index as u8)
            );
        }
        for (id, _, _) in DIRECTIONS {
            let position = match label_text(window, id).as_str() {
                "↖" => Position::AboveLeft,
                "↑" => Position::Above,
                "↗" => Position::AboveRight,
                "↙" => Position::BelowLeft,
                "↓" => Position::Below,
                "↘" => Position::BelowRight,
                arrow => panic!("Unexpected direction {arrow}"),
            };
            click(id);
            assert_eq!(read(window).unwrap().tooltip.position, position);
        }
        click(SAVINGS);
        click(RESET_TOOLTIP);
        let draft = read(window).unwrap();
        assert_eq!(draft.tooltip, Tooltip::default());
        assert_eq!(draft.delay_ms, 615);
        click(DISCARD);
        assert!(!has_changes(window));
        DestroyWindow(window);
    }
}

#[test]
fn legacy_preferences_survive_a_multi_page_edit_and_restart() {
    let dir = std::env::temp_dir().join(format!("pricelens-form-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("settings.txt"),
        "false\n750\n5,25\n\n80\n19 true 20 true 3 false\nCtrl+Shift+F11\noff\n",
    )
    .unwrap();
    unsafe {
        let (window, _) = create_window().unwrap();
        populate(window, Settings::load(&dir).unwrap());
        set_text(window, DELAY, "1");
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        SendDlgItemMessageW(window, SAVINGS, BM_CLICK, 0, 0);
        ShowWindow(window, SW_SHOWNOACTIVATE);
        ShowWindow(window, SW_HIDE);
        ShowWindow(window, SW_SHOWNOACTIVATE);
        assert!(checked(window, TOOLTIP));
        let click = |id| {
            SendDlgItemMessageW(window, id, BM_CLICK, 0, 0);
        };
        click(SAVE);
        let mut msg = std::mem::zeroed();
        assert_ne!(PeekMessageW(&mut msg, window, APPLY, APPLY, PM_REMOVE), 0);
        assert!(apply(window, &dir.join("settings.txt"), None).is_err());
        assert_ne!(IsWindowVisible(GetDlgItem(window, DISCARD)), 0);
        apply(window, &dir, None).unwrap();
        assert_eq!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        assert_ne!(IsWindowVisible(window), 0);
        click(SAVINGS);
        click(DISCARD);
        assert!(checked(window, SAVINGS));
        DestroyWindow(window);
    }
    let restored = Settings::load(&dir).unwrap();
    assert_eq!(restored.delay_ms, 1);
    assert!(!restored.autostart);
    assert_eq!(restored.manual.rub_kzt.unwrap().decimal(), "5,25");
    assert_eq!(restored.manual.usd_rub.unwrap().decimal(), "80");
    assert_eq!(restored.hotkeys[0].unwrap().to_string(), "Ctrl+Shift+F11");
    assert_eq!(restored.hotkeys[1], None);
    assert_eq!(
        restored.tooltip,
        Tooltip {
            font: 19,
            light: true,
            transparency: 20,
            position: Position::Above,
            precision: 3,
            savings: true
        }
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recording_an_active_shortcut_marks_both_commands_until_corrected() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        select_section(window, HOTKEYS);
        let mut rows = shortcuts::rows();
        let first = rows.next().unwrap();
        let second = rows.next().unwrap();
        SendDlgItemMessageW(window, second.key, BM_CLICK, 0, 0);
        assert!(capture_shortcut(
            window,
            &MSG {
                hwnd: window,
                message: WM_HOTKEY,
                wParam: 1,
                lParam: (b'C' as isize) << 16 | 3,
                ..std::mem::zeroed()
            }
        ));
        assert!(
            apply(
                window,
                &std::env::temp_dir().join("pricelens-duplicate"),
                None
            )
            .is_err()
        );
        for row in [&first, &second] {
            assert!(label_text(window, row.warning).contains("PriceLens"));
        }
        SendDlgItemMessageW(window, second.reset, BM_CLICK, 0, 0);
        for row in [&first, &second] {
            assert_eq!(label_text(window, row.warning), "");
        }
        DestroyWindow(window);
    }
}

#[test]
fn applied_shortcut_opens_diagnostics_after_restart() {
    use crate::hotkeys::{EMPTY, Hotkeys};
    unsafe {
        let dir = std::env::temp_dir().join(format!("pricelens-hotkey-{}", std::process::id()));
        let mut settings = Settings {
            hotkeys: EMPTY,
            ..Default::default()
        };
        for restart in [false, true] {
            let (window, _) = create_window().unwrap();
            let mut keys = Hotkeys::new(window);
            if restart {
                settings = Settings::load(&dir).unwrap();
                assert!(keys.apply(settings.hotkeys).is_empty());
            }
            populate(window, settings);
            if !restart {
                ShowWindow(window, SW_SHOWNOACTIVATE);
                select_section(window, HOTKEYS);
                let row = shortcuts::rows().last().unwrap();
                SendDlgItemMessageW(window, row.key, BM_CLICK, 0, 0);
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
                with_modifiers(&[VK_CONTROL, VK_MENU, VK_SHIFT], || {
                    assert!(capture_shortcut(
                        window,
                        &MSG {
                            hwnd: GetDlgItem(window, row.key),
                            message: WM_SYSKEYDOWN,
                            wParam: VK_9.into(),
                            ..std::mem::zeroed()
                        }
                    ));
                });
                apply(window, &dir, Some(&mut keys)).unwrap();
            }
            assert!(!diagnostics_selected(window));
            assert_ne!(
                PostMessageW(window, WM_HOTKEY, 4, (b'9' as isize) << 16 | 7),
                0
            );
            let mut msg = std::mem::zeroed();
            assert_ne!(
                PeekMessageW(&mut msg, window, WM_HOTKEY, WM_HOTKEY, PM_REMOVE),
                0
            );
            assert!(!capture_shortcut(window, &msg));
            let action = keys.action(msg.wParam, msg.lParam).unwrap();
            crate::open_command(window, action, true);
            assert!(diagnostics_selected(window));
            drop(keys);
            DestroyWindow(window);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn retry_saved_shortcut_after_startup_conflict_without_editing() {
    use crate::hotkeys::{EMPTY, Hotkeys};
    unsafe {
        let (window, _) = create_window().unwrap();
        let mut keys = Hotkeys::new(window);
        let mut other = Hotkeys::new(null_mut());
        let mut hotkeys = EMPTY;
        hotkeys[1] = Some("Ctrl+Alt+Shift+F10".parse().unwrap());
        assert!(other.apply(hotkeys).is_empty());
        crate::Launch::from_args(["--background".into()]).prepare_window(
            window,
            Settings {
                hotkeys,
                ..Default::default()
            },
        );
        report_hotkeys(window, &keys.apply(hotkeys));
        assert_eq!(IsWindowVisible(window), 0);
        crate::open_command(window, crate::Action::Open, false);
        assert!(checked(window, GENERAL));
        SendDlgItemMessageW(window, HOTKEYS, BM_CLICK, 0, 0);
        let row = shortcuts::rows().nth(1).unwrap();
        assert!(label_text(window, row.warning).contains("F10"));
        drop(other);
        assert_ne!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        SendDlgItemMessageW(window, SAVE, BM_CLICK, 0, 0);
        let mut msg = std::mem::zeroed();
        assert_ne!(PeekMessageW(&mut msg, window, APPLY, APPLY, PM_REMOVE), 0);
        let dir =
            std::env::temp_dir().join(format!("pricelens-startup-retry-{}", std::process::id()));
        apply(window, &dir, Some(&mut keys)).unwrap();
        assert_eq!(
            keys.action(2, (0x79 << 16) | 7),
            Some(crate::hotkeys::Action::Open)
        );
        assert_eq!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        drop(keys);
        DestroyWindow(window);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn occupied_shortcut_keeps_the_draft_available_for_retry() {
    use crate::hotkeys::{EMPTY, Hotkeys};
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let mut other = Hotkeys::new(null_mut());
        let mut bindings = EMPTY;
        bindings[0] = Some("Ctrl+Alt+Shift+F9".parse().unwrap());
        assert!(other.apply(bindings).is_empty());
        populate(
            window,
            Settings {
                hotkeys: EMPTY,
                ..Default::default()
            },
        );
        let mut keys = Hotkeys::new(window);
        let dir = std::env::temp_dir().join(format!("pricelens-retry-{}", std::process::id()));
        select_section(window, HOTKEYS);
        let row = shortcuts::rows().next().unwrap();
        SendDlgItemMessageW(window, row.key, BM_CLICK, 0, 0);
        {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
            with_modifiers(&[VK_CONTROL, VK_MENU, VK_SHIFT], || {
                raw_shortcut(window, VK_F9, false)
            });
            raw_shortcut(window, VK_F9, true);
        }
        assert_eq!(label_text(window, row.key), "Ctrl+Alt+Shift+F9");
        set_text(window, DELAY, "890");
        assert!(
            apply(window, &dir, Some(&mut keys))
                .err()
                .unwrap()
                .contains("F9")
        );
        assert!(checked(window, HOTKEYS));
        assert_ne!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        assert!(!dir.join("settings.txt").exists());
        let warning = shortcuts::rows().next().unwrap().warning;
        assert!(label_text(window, warning).contains("другой программой"));
        let second = shortcuts::rows().nth(1).unwrap();
        SendDlgItemMessageW(window, second.reset, BM_CLICK, 0, 0);
        assert!(label_text(window, warning).contains("другой программой"));
        SendDlgItemMessageW(window, second.disable, BM_CLICK, 0, 0);
        drop(other);
        apply(window, &dir, Some(&mut keys)).unwrap();
        assert_eq!(label_text(window, warning), "");
        assert_eq!(Settings::load(&dir).unwrap().delay_ms, 890);
        assert_eq!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        drop(keys);
        DestroyWindow(window);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn savings_preview_does_not_overpaint_rate_status() {
    unsafe {
        let (window, _) = create_window().unwrap();
        let dpi = layout::dpi(window) as i32;
        SetWindowPos(
            window,
            HWND_TOP,
            10,
            10,
            868 * dpi / 96,
            575 * dpi / 96,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        SendDlgItemMessageW(window, TOOLTIP, BM_CLICK, 0, 0);
        SendDlgItemMessageW(window, THEME, CB_SETCURSEL, 1, 0);
        RedrawWindow(
            window,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
        let footer = GetDlgItem(window, RATE_STATUS);
        let mut r = std::mem::zeroed();
        GetClientRect(footer, &mut r);
        let sample = || {
            let dc = GetDC(footer);
            let pixel = GetPixel(dc, r.right / 2, 1);
            ReleaseDC(footer, dc);
            pixel
        };
        assert_eq!(sample(), 0x262120);
        for _ in 0..4 {
            SendDlgItemMessageW(window, SAVINGS, BM_CLICK, 0, 0);
            UpdateWindow(GetDlgItem(window, PREVIEW));
            assert_eq!(sample(), 0x262120);
        }
        DestroyWindow(window);
    }
}

#[test]
fn window_theme_previews_discards_and_applies_independently() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNA);
        let choose = |index| {
            SendDlgItemMessageW(window, WINDOW_THEME, CB_SETCURSEL, index, 0);
            SendMessageW(
                window,
                WM_COMMAND,
                WINDOW_THEME as usize | ((CBN_SELCHANGE as usize) << 16),
                0,
            );
        };
        choose(1);
        assert_ne!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        assert_eq!(read(window).unwrap().window_theme, WindowTheme::Light);
        SendDlgItemMessageW(window, DISCARD, BM_CLICK, 0, 0);
        assert_eq!(read(window).unwrap().window_theme, WindowTheme::Dark);
        choose(2);
        let dir = std::env::temp_dir().join(format!("pricelens-theme-{}", std::process::id()));
        apply(window, &dir, None).unwrap();
        let saved = Settings::load(&dir).unwrap();
        assert_eq!(saved.window_theme, WindowTheme::System);
        assert_eq!(saved.tooltip, Tooltip::default());
        DestroyWindow(window);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn tab_opens_context_help_for_delay_and_every_global_command() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        let check = |field, expected: &str| {
            let button = GetNextDlgTabItem(window, GetDlgItem(window, field), 0);
            assert_eq!(label_text(window, GetDlgCtrlID(button)), "?");
            SetFocus(button);
            let card = GetDlgItem(window, help::CARD);
            assert_ne!(IsWindowVisible(card), 0);
            assert!(label_text(window, help::CARD).contains(expected));
            SendMessageW(window, WM_SIZE, SIZE_RESTORED as usize, 0);
            assert_ne!(IsWindowVisible(card), 0);
            SetFocus(GetDlgItem(window, field));
            assert_eq!(IsWindowVisible(card), 0);
        };
        check(DELAY, "300 мс");
        select_section(window, HOTKEYS);
        for (row, key) in
            shortcuts::rows().zip(["Ctrl+Alt+C", "Ctrl+Alt+S", "Ctrl+Alt+R", "Ctrl+Alt+D"])
        {
            check(row.key, key);
        }
        DestroyWindow(window);
    }
}

#[test]
fn windows_notifications_refresh_system_colors_and_stop_motion() {
    unsafe {
        appearance::WINDOWS.set(Some((false, false)));
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNA);
        populate(
            window,
            Settings {
                window_theme: WindowTheme::System,
                ..Settings::default()
            },
        );
        let background = || {
            let dc = GetDC(window);
            SendMessageW(
                window,
                WM_CTLCOLORSTATIC,
                dc as usize,
                GetDlgItem(window, STATUS) as isize,
            );
            let color = GetBkColor(dc);
            ReleaseDC(window, dc);
            color
        };
        assert_eq!(background(), 0x262120);
        appearance::WINDOWS.set(Some((true, false)));
        SendMessageW(window, WM_SETTINGCHANGE, 0, 0);
        assert_eq!(background(), 0xf8f4f2);
        assert_eq!(KillTimer(window, appearance::TIMER), 0);
        appearance::WINDOWS.set(Some((false, true)));
        SendMessageW(window, WM_THEMECHANGED, 0, 0);
        assert_eq!(background(), 0xf8f4f2);
        ShowWindow(window, SW_HIDE);
        assert_eq!(KillTimer(window, appearance::TIMER), 0);
        assert_eq!(background(), 0x262120);
        DestroyWindow(window);
        appearance::WINDOWS.set(None);
    }
}

#[test]
fn dismissing_an_apply_error_returns_to_the_invalid_field() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        set_text(window, DELAY, "0");
        let reason = read(window).err().unwrap();
        show_error(window, &reason);
        assert_eq!(label_text(window, QUESTION), reason);
        assert_eq!(IsWindowVisible(GetDlgItem(window, QUIT)), 0);
        SendDlgItemMessageW(window, IDCANCEL, BM_CLICK, 0, 0);
        assert_eq!(GetFocus(), GetDlgItem(window, DELAY));
        assert_eq!(input(window, DELAY).unwrap(), "0");
        SendMessageW(window, WM_CLOSE, 0, 0);
        assert_ne!(IsWindowVisible(GetDlgItem(window, QUIT)), 0);
        DestroyWindow(window);
    }
}

#[test]
fn keyboard_enters_settings_and_tabs_through_the_whole_form() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        SetFocus(window);
        SendMessageW(window, WM_KEYDOWN, 9, 0);
        assert_eq!(GetFocus(), GetDlgItem(window, GENERAL));
        set_text(window, DELAY, "410");
        for (page, _) in SECTIONS {
            select_section(window, page);
            SetFocus(GetDlgItem(window, page));
            let mut expected = Vec::new();
            let mut child = GetWindow(window, GW_CHILD);
            while !child.is_null() {
                if IsWindowVisible(child) != 0
                    && windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(child) != 0
                    && GetWindowLongW(child, GWL_STYLE) as u32 & WS_TABSTOP != 0
                {
                    expected.push(GetDlgCtrlID(child));
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
            for _ in 0..expected.len() {
                let msg = MSG {
                    hwnd: GetFocus(),
                    message: WM_KEYDOWN,
                    wParam: 9,
                    ..std::mem::zeroed()
                };
                assert_ne!(IsDialogMessageW(window, &msg), 0);
                reveal_focus(window);
                let id = GetDlgCtrlID(GetFocus());
                expected.retain(|&item| item != id);
            }
            assert!(expected.is_empty(), "page {page} skipped {expected:?}");
        }
        DestroyWindow(window);
    }
}

#[test]
fn mouse_hover_opens_help_without_taking_keyboard_focus() {
    use windows_sys::Win32::UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE};
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        let edit = GetDlgItem(window, DELAY);
        SetFocus(edit);
        let button = GetDlgItem(window, help::button(DELAY));
        let card = GetDlgItem(window, help::CARD);
        SendMessageW(button, WM_MOUSEMOVE, 0, 0);
        assert_eq!(IsWindowVisible(card), 0);
        SendMessageW(button, WM_MOUSEHOVER, 0, 0);
        assert_ne!(IsWindowVisible(card), 0);
        assert_eq!(GetFocus(), edit);
        SendMessageW(button, WM_MOUSELEAVE, 0, 0);
        assert_eq!(IsWindowVisible(card), 0);
        DestroyWindow(window);
    }
}

#[test]
fn general_aligns_help_and_controls_without_moving_rows_on_hover() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let bounds = control_bounds(window);
        let center = |id| {
            let r = bounds(id);
            (r.left + r.right) / 2
        };
        let mut top = bounds(HEADING).bottom;
        for field in [RECOGNITION, DELAY, STARTUP, WINDOW_THEME] {
            let question = help::button(field);
            let r = bounds(field);
            assert!(
                r.top >= top && r.bottom <= bounds(STATUS).top,
                "field {field}"
            );
            assert!((center(field) - center(DELAY)).abs() <= 1);
            assert!((center(question) - center(help::button(DELAY))).abs() <= 1);
            assert!(bounds(question).right < r.left);
            if field == STARTUP {
                assert!(
                    r.right - r.left <= r.bottom - r.top + 1,
                    "the checkbox should not toggle from empty card space"
                );
            }
            SendDlgItemMessageW(
                window,
                question,
                windows_sys::Win32::UI::Controls::WM_MOUSEHOVER,
                0,
                0,
            );
            assert_ne!(IsWindowVisible(GetDlgItem(window, help::CARD)), 0);
            assert_eq!(bounds(field).top, r.top);
            top = r.bottom;
        }
        DestroyWindow(window);
    }
}

#[test]
fn draft_actions_share_a_bar_above_the_statuses_even_in_a_narrow_window() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let bounds = control_bounds(window);
        for width in [1020, 560, 360] {
            let dpi = layout::dpi(window) as i32;
            SetWindowPos(
                window,
                null_mut(),
                0,
                0,
                width * dpi / 96,
                640 * dpi / 96,
                SWP_NOMOVE | SWP_NOZORDER,
            );
            set_text(window, DELAY, "615");
            assert!(bounds(DISCARD).right < bounds(SAVE).left);
            assert_eq!(bounds(DISCARD).top, bounds(SAVE).top);
            assert!(bounds(SAVE).bottom <= bounds(STATUS).top);
            assert!(bounds(ABOUT).bottom <= bounds(SAVE).top);
            let heading_top = bounds(HEADING).top;
            for action in [SAVE, DISCARD] {
                SetFocus(GetDlgItem(window, action));
                reveal_focus(window);
                assert_eq!(bounds(HEADING).top, heading_top);
            }
            SendDlgItemMessageW(window, DISCARD, BM_CLICK, 0, 0);
            assert_eq!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
        }
        DestroyWindow(window);
    }
}

#[test]
fn status_refresh_keeps_keyboard_help_open() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        let help_button = GetDlgItem(window, help::button(DELAY));
        SetFocus(help_button);
        show_rates(window, &crate::rates::Status::control());
        assert_eq!(GetFocus(), help_button);
        assert_ne!(IsWindowVisible(GetDlgItem(window, help::CARD)), 0);
        DestroyWindow(window);
    }
}

#[test]
fn scrollbar_follows_window_theme_and_wheel_position() {
    unsafe {
        appearance::WINDOWS.set(Some((false, false)));
        let (window, _) = create_window().unwrap();
        SetWindowPos(
            window,
            HWND_TOP,
            10,
            10,
            1,
            1,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let bar = GetDlgItem(window, SCROLL);
        let sample = |bottom: bool| {
            RedrawWindow(
                window,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
            assert_ne!(IsWindowVisible(bar), 0);
            let mut r = std::mem::zeroed();
            GetClientRect(bar, &mut r);
            let y = if bottom {
                r.bottom * 4 / 5
            } else {
                r.bottom / 5
            };
            let dc = GetDC(bar);
            let colors = (GetPixel(dc, 1, y), GetPixel(dc, r.right / 2, y));
            ReleaseDC(bar, dc);
            colors
        };
        for (theme, background) in [
            (WindowTheme::Dark, 0x262120),
            (WindowTheme::Light, 0xf8f4f2),
        ] {
            populate(
                window,
                Settings {
                    window_theme: theme,
                    ..Settings::default()
                },
            );
            SendMessageW(window, WM_VSCROLL, SB_TOP as usize, 0);
            let (track, thumb) = sample(false);
            assert_eq!(track, background);
            assert_ne!(thumb, track);
            assert_eq!(sample(true).1, track);
            for _ in 0..5 {
                SendMessageW(window, WM_MOUSEWHEEL, (-120i32 as usize) << 16, 0);
            }
            assert_eq!(sample(true).1, thumb);
            assert_eq!(sample(false).1, track);
        }
        DestroyWindow(window);
        appearance::WINDOWS.set(None);
    }
}

#[test]
fn dragging_the_scrollbar_moves_the_page_and_keeps_navigation_fixed() {
    unsafe {
        let (window, _) = create_window().unwrap();
        SetWindowPos(window, HWND_TOP, 10, 10, 1, 1, SWP_SHOWWINDOW);
        let bar = GetDlgItem(window, SCROLL);
        let bounds = control_bounds(window);
        RedrawWindow(
            window,
            null(),
            null_mut(),
            RDW_ALLCHILDREN | RDW_UPDATENOW | RDW_INVALIDATE,
        );
        let nav = bounds(GENERAL).top;
        let before = bounds(WINDOW_THEME).bottom;
        let mut r = std::mem::zeroed();
        GetClientRect(bar, &mut r);
        let point = |y: i32| ((y << 16) | (r.right / 2)) as isize;
        SendMessageW(bar, WM_LBUTTONDOWN, 1, point(r.bottom / 5));
        SendMessageW(bar, WM_MOUSEMOVE, 1, point(r.bottom * 2 / 3));
        assert!(bounds(WINDOW_THEME).bottom < before);
        SendMessageW(bar, WM_LBUTTONUP, 0, point(r.bottom * 2 / 3));
        assert!(bounds(WINDOW_THEME).bottom <= bounds(STATUS).top);
        let bottom = bounds(WINDOW_THEME).bottom;
        let click = |y| {
            SendMessageW(bar, WM_LBUTTONDOWN, 1, point(y));
            SendMessageW(bar, WM_LBUTTONUP, 0, point(y));
        };
        click(2);
        let line = bounds(WINDOW_THEME).bottom;
        assert!(line > bottom && line < before);
        click(r.bottom - 2);
        assert_eq!(bounds(WINDOW_THEME).bottom, bottom);
        click(r.bottom / 5);
        assert_eq!(bounds(WINDOW_THEME).bottom, before);
        assert_eq!(bounds(GENERAL).top, nav);
        DestroyWindow(window);
    }
}

#[test]
fn clicking_empty_space_closes_help_even_after_a_status_refresh() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        let question = GetDlgItem(window, help::button(DELAY));
        let card = GetDlgItem(window, help::CARD);
        SendMessageW(question, BM_CLICK, 0, 0);
        assert_ne!(IsWindowVisible(card), 0);
        let background = windows_sys::Win32::Foundation::POINT { x: 2, y: 2 };
        assert_eq!(
            ChildWindowFromPointEx(window, background, CWP_SKIPINVISIBLE),
            window
        );
        let point = ((background.y << 16) | background.x) as isize;
        SendMessageW(window, WM_LBUTTONDOWN, 1, point);
        SendMessageW(window, WM_LBUTTONUP, 0, point);
        assert_eq!(IsWindowVisible(card), 0);
        assert_eq!(GetFocus(), window);
        show_rates(window, &crate::rates::Status::control());
        SendMessageW(window, WM_SIZE, SIZE_RESTORED as usize, 0);
        assert_eq!(IsWindowVisible(card), 0);
        SendMessageW(question, BM_CLICK, 0, 0);
        assert_ne!(IsWindowVisible(card), 0);
        DestroyWindow(window);
    }
}

#[test]
fn clicking_help_or_a_non_focusable_label_dismisses_it_and_controls_still_work() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        let question = GetDlgItem(window, help::button(DELAY));
        let card = GetDlgItem(window, help::CARD);
        for target in [
            GetDlgItem(window, DELAY_LABEL),
            card,
            question,
            GetDlgItem(window, STARTUP),
        ] {
            SendMessageW(question, BM_CLICK, 0, 0);
            assert_ne!(IsWindowVisible(card), 0);
            SendMessageW(target, WM_LBUTTONDOWN, 1, 0x00050005);
            SendMessageW(target, WM_LBUTTONUP, 0, 0x00050005);
            assert_eq!(IsWindowVisible(card), 0, "target {}", GetDlgCtrlID(target));
        }
        assert!(!checked(window, STARTUP));
        DestroyWindow(window);
    }
}

#[test]
fn clicking_the_background_releases_focus_without_losing_the_draft() {
    unsafe {
        let (window, _) = create_window().unwrap();
        ShowWindow(window, SW_SHOW);
        let edit = focus_delay_draft(window);
        for (field, background) in [
            (edit, window),
            (
                GetDlgItem(window, WINDOW_THEME),
                GetDlgItem(window, DELAY_LABEL),
            ),
            (GetDlgItem(window, STARTUP), GetDlgItem(window, ROWS[0].0)),
        ] {
            SetFocus(field);
            assert_eq!(GetFocus(), field);
            SendMessageW(background, WM_LBUTTONDOWN, 1, 0x00020002);
            SendMessageW(background, WM_LBUTTONUP, 0, 0x00020002);
            assert_eq!(GetFocus(), window);
            assert_eq!(input(window, DELAY).as_deref(), Some("615"));
            assert_ne!(IsWindowVisible(GetDlgItem(window, SAVE)), 0);
            SendMessageW(window, WM_KEYDOWN, 9, 0);
            assert_eq!(GetFocus(), GetDlgItem(window, GENERAL));
        }
        DestroyWindow(window);
    }
}
