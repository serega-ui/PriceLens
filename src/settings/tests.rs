use super::*;

#[test]
fn upgrading_windows_startup_replaces_the_old_command_and_preserves_preferences() {
    let id = format!("pricelens-upgrade-{}", std::process::id());
    let dir = std::env::temp_dir().join(&id);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.txt");
    // Never touch the user's Run key in tests.
    let key = format!("Software\\{id}");
    let wide: Vec<_> = key.encode_utf16().chain([0]).collect();
    let old = r#""C:\Old PriceLens\pricelens.exe""#;
    let command: Vec<_> = old.encode_utf16().chain([0]).collect();
    unsafe {
        assert_eq!(
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide.as_ptr(),
                w!("PriceLens"),
                REG_SZ,
                command.as_ptr().cast(),
                size_of_val(command.as_slice()) as u32
            ),
            ERROR_SUCCESS
        );
    }
    for enabled in [true, false] {
        let saved = format!(
            "{enabled}\n750\n5,1\n\n80,25\n19 true 20 true 3 false\nCtrl+Shift+F8\noff\nCtrl+Alt+R\nCtrl+Alt+D\nsystem\n"
        );
        fs::write(&file, &saved).unwrap();
        let prefs = Settings::load(&dir).unwrap();
        if !enabled {
            // Disabling in the previous version removed its Run value.
            prefs.register_startup_at(&key).unwrap();
        }
        for _ in 0..2 {
            prefs
                .migrate_startup(crate::Launch::from_args([]), &key)
                .unwrap();
        }
        let mut data = [0u16; 1024];
        let mut size = size_of_val(&data) as u32;
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide.as_ptr(),
                w!("PriceLens"),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if enabled {
            assert_eq!(result, ERROR_SUCCESS);
            assert_eq!(
                String::from_utf16_lossy(&data[..size as usize / 2]),
                format!(
                    "\"{}\" --background\0",
                    std::env::current_exe().unwrap().display()
                )
            );
        } else {
            assert_eq!(result, ERROR_FILE_NOT_FOUND);
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), saved);
        let restored = Settings::load(&dir).unwrap();
        assert_eq!(restored.autostart, enabled);
        assert_eq!(restored.manual.usd_rub.unwrap().decimal(), "80,25");
        assert_eq!(restored.hotkeys[0].unwrap().to_string(), "Ctrl+Shift+F8");
        assert_eq!(restored.hotkeys[1], None);
        assert_eq!(restored.tooltip.font, 19);
        assert_eq!(restored.window_theme, WindowTheme::System);
    }
    unsafe {
        assert_eq!(
            RegDeleteKeyW(HKEY_CURRENT_USER, wide.as_ptr()),
            ERROR_SUCCESS
        )
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn settings_survive_restart_with_autostart_disabled() {
    let dir = std::env::temp_dir().join(format!("pricelens-settings-{}", std::process::id()));
    let initial = Settings::load(&dir).unwrap();
    assert!(initial.autostart);
    assert_eq!(initial.window_theme, WindowTheme::Dark);
    assert_eq!(initial.delay_ms, 300);
    assert_eq!(initial.tooltip.position, Position::BelowRight);
    let changed = Settings {
        autostart: false,
        delay_ms: 750,
        window_theme: WindowTheme::System,
        tooltip: Tooltip {
            font: 19,
            light: true,
            transparency: 20,
            position: Position::AboveLeft,
            precision: 3,
            savings: false,
        },
        ..initial
    };
    changed.save(&dir).unwrap();
    let restored = Settings::load(&dir).unwrap();
    assert_eq!(restored.tooltip, changed.tooltip);
    assert_eq!(restored.window_theme, WindowTheme::System);
    for position in Position::ALL {
        let mut prefs = changed;
        prefs.tooltip.position = position;
        prefs.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir).unwrap().tooltip, prefs.tooltip);
    }
    for (old, position) in [("false", Position::Below), ("true", Position::Above)] {
        fs::write(
            dir.join("settings.txt"),
            format!("false\n750\n\n\n\n19 true 20 {old} 3 false\n"),
        )
        .unwrap();
        assert_eq!(
            Settings::load(&dir).unwrap().tooltip,
            Tooltip {
                position,
                ..changed.tooltip
            }
        );
    }
    assert!(!restored.autostart);
    assert_eq!(restored.delay_ms, 750);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn manual_rates_survive_restart_and_override_only_selected_pairs() {
    use pricelens::{Amount, Currency::USD, Rate};
    let dir = std::env::temp_dir().join(format!("pricelens-manual-{}", std::process::id()));
    let mut prefs = Settings::default();
    prefs.manual.usd_rub = Rate::manual("80,25");
    prefs.manual.rub_kzt = Rate::manual("5.1");
    prefs.save(&dir).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("settings.txt")).unwrap(),
        "true\n300\n5,1\n\n80,25\n15 false 6 below-right 2 true\nCtrl+Alt+C\nCtrl+Alt+S\nCtrl+Alt+R\nCtrl+Alt+D\ndark\n"
    );
    let restored = Settings::load(&dir).unwrap();
    let ten = Amount {
        minor: 1000,
        currency: USD,
    };
    let mut official = crate::rates::Status::default();
    official.rates.usd_kzt = Some(Rate::new(500, 1));
    assert_eq!(
        official
            .effective(restored.manual)
            .rates
            .equivalents(&ten, 2),
        ["5 000,00 ₸", "802,50 ₽"]
    );
    assert_eq!(restored.manual.rub_kzt.unwrap().decimal(), "5,1");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_settings_gain_defaults_and_keep_reassigned_and_disabled_hotkeys() {
    let dir = std::env::temp_dir().join(format!("pricelens-keys-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("settings.txt"), "false\n450\n").unwrap();
    let mut prefs = Settings::load(&dir).unwrap();
    assert_eq!(prefs.window_theme, WindowTheme::Dark);
    assert_eq!(
        prefs.hotkeys.map(|key| key.unwrap().to_string()),
        ["Ctrl+Alt+C", "Ctrl+Alt+S", "Ctrl+Alt+R", "Ctrl+Alt+D"]
    );
    prefs.hotkeys[0] = Some("Ctrl+Shift+F8".parse().unwrap());
    prefs.hotkeys[2] = None;
    prefs.save(&dir).unwrap();
    assert_eq!(Settings::load(&dir).unwrap().hotkeys, prefs.hotkeys);
    fs::remove_dir_all(dir).unwrap();
}
