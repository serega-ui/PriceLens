use pricelens::{DirectRates, Rate};
use std::{
    fs, io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::*,
    },
    core::w,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    Below,
    Above,
    BelowRight,
    AboveRight,
    BelowLeft,
    AboveLeft,
}

impl Position {
    pub const ALL: [Self; 6] = [
        Self::Below,
        Self::Above,
        Self::BelowRight,
        Self::AboveRight,
        Self::BelowLeft,
        Self::AboveLeft,
    ];

    pub fn above(self) -> bool {
        matches!(self, Self::Above | Self::AboveLeft | Self::AboveRight)
    }

    fn key(self) -> &'static str {
        match self {
            // Keep the original boolean values for the two vertical positions.
            Self::Below => "false",
            Self::Above => "true",
            Self::BelowRight => "below-right",
            Self::AboveRight => "above-right",
            Self::BelowLeft => "below-left",
            Self::AboveLeft => "above-left",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tooltip {
    pub font: u8,
    pub light: bool,
    pub transparency: u8,
    pub position: Position,
    pub precision: u8,
    pub savings: bool,
}

impl Default for Tooltip {
    fn default() -> Self {
        Self {
            font: 15,
            light: false,
            transparency: 6,
            position: Position::BelowRight,
            precision: 2,
            savings: true,
        }
    }
}

impl Tooltip {
    pub const FONT_SIZES: std::ops::RangeInclusive<u8> = 13..=19;
    pub const MAX_PRECISION: u8 = 4;
    pub const TRANSPARENCY_PERCENTAGES: [u8; 5] = [0, 6, 10, 20, 30];

    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_whitespace();
        Some(Self {
            font: fields
                .next()?
                .parse()
                .ok()
                .filter(|v| Self::FONT_SIZES.contains(v))?,
            light: fields.next()?.parse().ok()?,
            transparency: fields
                .next()?
                .parse()
                .ok()
                .filter(|v| Self::TRANSPARENCY_PERCENTAGES.contains(v))?,
            position: {
                let key = fields.next()?;
                Position::ALL.into_iter().find(|p| p.key() == key)?
            },
            precision: fields
                .next()?
                .parse()
                .ok()
                .filter(|v| *v <= Self::MAX_PRECISION)?,
            savings: fields.next()?.parse().ok()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowTheme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub window_theme: WindowTheme,
    pub hotkeys: crate::hotkeys::Bindings,
    pub tooltip: Tooltip,
    pub manual: DirectRates,
    pub autostart: bool,
    pub delay_ms: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkeys: crate::hotkeys::defaults(),
            window_theme: WindowTheme::Dark,
            tooltip: Tooltip::default(),
            manual: DirectRates::default(),
            autostart: true,
            delay_ms: 300,
        }
    }
}

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn directory() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("PriceLens")
}

impl Settings {
    pub fn delay(self) -> std::time::Duration {
        std::time::Duration::from_millis(self.delay_ms.into())
    }

    pub fn parse_delay(text: &str) -> Option<u32> {
        text.parse().ok().filter(|v| (1..=60000).contains(v))
    }

    pub fn load(dir: &Path) -> io::Result<Self> {
        let data = match fs::read_to_string(dir.join("settings.txt")) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut lines = data.lines();
        let autostart = lines
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or(io::ErrorKind::InvalidData)?;
        let delay_ms = lines
            .next()
            .and_then(Self::parse_delay)
            .ok_or(io::ErrorKind::InvalidData)?;
        // Older files end after the delay. A blank line selects the bank.
        Ok(Self {
            manual: DirectRates::from_values(std::array::from_fn(|_| {
                lines.next().and_then(Rate::manual)
            })),
            tooltip: lines.next().and_then(Tooltip::parse).unwrap_or_default(),
            hotkeys: crate::hotkeys::defaults().map(|default| match lines.next() {
                None => default,
                Some(line) => line.parse().ok(),
            }),
            window_theme: match lines.next() {
                Some("light") => WindowTheme::Light,
                Some("system") => WindowTheme::System,
                _ => WindowTheme::Dark,
            },
            autostart,
            delay_ms,
        })
    }

    fn save(self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("settings-{}.tmp", std::process::id()));
        let mut data = format!("{}\n{}\n", self.autostart, self.delay_ms);
        for rate in self.manual.values() {
            if let Some(rate) = rate {
                data.push_str(&rate.decimal());
            }
            data.push('\n');
        }
        let Tooltip {
            font,
            light,
            transparency,
            position,
            precision,
            savings,
        } = self.tooltip;
        data.push_str(&format!(
            "{font} {light} {transparency} {} {precision} {savings}\n",
            position.key()
        ));
        for key in self.hotkeys {
            data.push_str(&key.map(|k| k.to_string()).unwrap_or_else(|| "off".into()));
            data.push('\n');
        }
        data.push_str(match self.window_theme {
            WindowTheme::Dark => "dark\n",
            WindowTheme::Light => "light\n",
            WindowTheme::System => "system\n",
        });
        fs::write(&tmp, data)?;
        fs::rename(tmp, dir.join("settings.txt"))
    }

    pub fn apply(self, previous: Self, dir: &Path) -> io::Result<()> {
        if self.autostart == previous.autostart {
            return self.save(dir);
        }
        self.register_startup_at(RUN_KEY)?;
        if let Err(e) = self.save(dir) {
            let _ = previous.register_startup_at(RUN_KEY);
            return Err(e);
        }
        Ok(())
    }

    pub fn migrate_startup(self, launch: crate::Launch, key: &str) -> io::Result<()> {
        if launch == crate::Launch::Manual && self.autostart {
            self.register_startup_at(key)?;
        }
        Ok(())
    }

    fn register_startup_at(self, key: &str) -> io::Result<()> {
        let key: Vec<_> = key.encode_utf16().chain([0]).collect();
        let name = w!("PriceLens");
        let result = if self.autostart {
            let exe = std::env::current_exe()?;
            let command: Vec<u16> = "\""
                .encode_utf16()
                .chain(exe.as_os_str().encode_wide())
                .chain("\" ".encode_utf16())
                .chain(crate::Launch::BACKGROUND_ARG.encode_utf16())
                .chain([0])
                .collect();
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name,
                    REG_SZ,
                    command.as_ptr().cast(),
                    size_of_val(command.as_slice()) as u32,
                )
            }
        } else {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name) }
        };
        if result == ERROR_SUCCESS || (!self.autostart && result == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(result as i32))
        }
    }
}
#[cfg(test)]
mod tests;
