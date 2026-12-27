use std::{fmt, str::FromStr};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

use windows_sys::Win32::Foundation::HWND;

pub type Bindings = [Option<Shortcut>; COMMANDS.len()];
pub const EMPTY: Bindings = [None; COMMANDS.len()];

pub struct Command {
    action: Action,
    pub label: &'static str,
    default_key: u8,
}

// Order in settings.txt and in the settings window.
pub const COMMANDS: [Command; 4] = [
    Command {
        action: Action::Toggle,
        label: "Переключить распознавание",
        default_key: b'C',
    },
    Command {
        action: Action::Open,
        label: "Открыть настройки",
        default_key: b'S',
    },
    Command {
        action: Action::Refresh,
        label: "Обновить курсы",
        default_key: b'R',
    },
    Command {
        action: Action::Diagnostics,
        label: "Переключить диагностику",
        default_key: b'D',
    },
];

pub fn defaults() -> Bindings {
    COMMANDS.map(|command| {
        Some(Shortcut {
            modifiers: MOD_CONTROL | MOD_ALT,
            key: command.default_key,
        })
    })
}

pub const MODIFIERS: [(u32, &str); 7] = [
    (MOD_CONTROL | MOD_ALT, "Ctrl+Alt"),
    (MOD_CONTROL | MOD_SHIFT, "Ctrl+Shift"),
    (MOD_ALT | MOD_SHIFT, "Alt+Shift"),
    (MOD_CONTROL | MOD_ALT | MOD_SHIFT, "Ctrl+Alt+Shift"),
    (MOD_CONTROL, "Ctrl"),
    (MOD_ALT, "Alt"),
    (MOD_SHIFT, "Shift"),
];

pub fn keys() -> impl Iterator<Item = u8> {
    (b'A'..=b'Z')
        .chain(b'0'..=b'9')
        .chain(VK_F1 as u8..=VK_F11 as u8)
}

pub fn key_name(key: u8) -> String {
    if key >= VK_F1 as u8 {
        format!("F{}", key - VK_F1 as u8 + 1)
    } else {
        char::from(key).to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub modifiers: u32,
    pub key: u8,
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (_, name) = MODIFIERS
            .iter()
            .find(|m| m.0 == self.modifiers)
            .ok_or(fmt::Error)?;
        write!(f, "{name}+{}", key_name(self.key))
    }
}

impl FromStr for Shortcut {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        let (prefix, name) = text.rsplit_once('+').ok_or(())?;
        let (modifiers, _) = MODIFIERS.into_iter().find(|m| m.1 == prefix).ok_or(())?;
        let key = keys().find(|&k| key_name(k) == name).ok_or(())?;
        Ok(Self { modifiers, key })
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    Toggle,
    Open,
    Refresh,
    Diagnostics,
    Exit,
}

#[derive(Clone, Copy)]
pub enum Conflict {
    Duplicate(Shortcut),
    Unavailable(Shortcut),
}

impl Conflict {
    pub fn key(self) -> Shortcut {
        match self {
            Self::Duplicate(key) | Self::Unavailable(key) => key,
        }
    }
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate(key) => write!(f, "{key} назначено нескольким командам PriceLens."),
            Self::Unavailable(key) => write!(
                f,
                "{key} занято другой программой или недоступно в Windows."
            ),
        }
    }
}

pub fn duplicate(bindings: &Bindings, i: usize) -> Option<Conflict> {
    let key = bindings[i]?;
    (bindings[..i].contains(&Some(key)) || bindings[i + 1..].contains(&Some(key)))
        .then_some(Conflict::Duplicate(key))
}

pub struct Hotkeys {
    window: HWND,
    active: Bindings,
}

impl Hotkeys {
    pub fn new(window: HWND) -> Self {
        Self {
            window,
            active: EMPTY,
        }
    }

    pub fn apply(&mut self, bindings: Bindings) -> Vec<Conflict> {
        let mut errors = Vec::new();
        let mut unique = bindings;
        for i in 0..bindings.len() {
            if let Some(conflict) = duplicate(&bindings, i) {
                let key = conflict.key();
                if !bindings[..i].contains(&Some(key)) {
                    errors.push(conflict);
                }
                unique[i] = None;
            }
        }
        // Release changed keys first so two commands can exchange shortcuts.
        for (i, key) in self.active.iter_mut().enumerate() {
            if key.is_some() && *key != unique[i] {
                unsafe {
                    UnregisterHotKey(self.window, i as i32 + 1);
                }
                *key = None;
            }
        }
        for (i, binding) in unique.into_iter().enumerate() {
            let Some(key) = binding else { continue };
            if self.active[i].is_some() {
                continue;
            }
            if unsafe {
                RegisterHotKey(
                    self.window,
                    i as i32 + 1,
                    key.modifiers | MOD_NOREPEAT,
                    key.key.into(),
                )
            } != 0
            {
                self.active[i] = Some(key);
            } else {
                errors.push(Conflict::Unavailable(key));
            }
        }
        errors
    }

    pub fn try_apply(&mut self, bindings: Bindings) -> Result<(), Vec<Conflict>> {
        let previous = self.active;
        let mut errors = self.apply(bindings);
        if errors.is_empty() {
            Ok(())
        } else {
            errors.extend(self.apply(previous));
            Err(errors)
        }
    }

    pub fn action(&self, id: usize, code: isize) -> Option<Action> {
        let i = id.checked_sub(1)?;
        let key = (*self.active.get(i)?)?;
        // A message queued before Apply may refer to a previous binding.
        (code as u32 == (u32::from(key.key) << 16 | key.modifiers)).then_some(COMMANDS[i].action)
    }
}
impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.apply(EMPTY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_shortcuts_disable_both_commands() {
        let mut app = Hotkeys::new(std::ptr::null_mut());
        let errors = app.apply([defaults()[0], None, defaults()[0], None]);
        assert_eq!(errors.len(), 1);
        assert!(
            errors[0].to_string().contains("Ctrl+Alt+C")
                && errors[0].to_string().contains("PriceLens")
        );
        for id in [1, 3] {
            assert_eq!(app.action(id, (b'C' as isize) << 16 | 3), None);
        }
    }

    #[test]
    fn only_registered_commands_run_and_replaced_keys_become_available() {
        let mut app = Hotkeys::new(std::ptr::null_mut());
        let keys = [
            "Ctrl+Alt+Shift+F5",
            "Ctrl+Alt+Shift+F6",
            "Ctrl+Alt+Shift+F7",
            "Ctrl+Alt+Shift+F8",
        ]
        .map(|s| Some(s.parse::<Shortcut>().unwrap()));
        assert!(app.apply(keys).is_empty());
        for (i, action) in [
            Action::Toggle,
            Action::Open,
            Action::Refresh,
            Action::Diagnostics,
        ]
        .into_iter()
        .enumerate()
        {
            let code = (VK_F5 as isize + i as isize) << 16 | 7;
            assert_eq!(app.action(i + 1, code), Some(action));
        }
        let changed = [keys[3], None, keys[2], None];
        assert!(app.apply(changed).is_empty());
        assert_eq!(app.action(1, (VK_F5 as isize) << 16 | 7), None);
        assert_eq!(app.action(2, (VK_F6 as isize) << 16 | 7), None);
        assert_eq!(
            app.action(1, (VK_F8 as isize) << 16 | 7),
            Some(Action::Toggle)
        );
        let other = std::thread::spawn(move || {
            let mut other = Hotkeys::new(std::ptr::null_mut());
            other.apply([keys[0], keys[1], keys[2], None])
        })
        .join()
        .unwrap();
        assert_eq!(other.len(), 1);
        assert!(other[0].to_string().contains("Ctrl+Alt+Shift+F7"));
    }
}
