use super::*;
use std::{fs, path::Path};

fn dominant(rect: RECT, screens: &[(RECT, u32)]) -> Option<(RECT, u32)> {
    let mut largest = 0;
    let mut winner = None;
    for &(bounds, candidate) in screens {
        let width = (rect.right.min(bounds.right) - rect.left.max(bounds.left)).max(0);
        let height = (rect.bottom.min(bounds.bottom) - rect.top.max(bounds.top)).max(0);
        let area = i64::from(width) * i64::from(height);
        if area > largest {
            largest = area;
            winner = Some((bounds, candidate));
        } else if area == largest {
            winner = None;
        }
    }
    winner
}

pub(super) fn dominant_dpi(rect: RECT, current: u32, screens: &[(RECT, u32)]) -> u32 {
    dominant(rect, screens).map_or(current, |(_, dpi)| dpi)
}

// Keep the title bar at the same height. On staggered or stacked displays
// even a centred resize can reverse the majority. Move only as far as needed.
pub(super) fn resized(r: RECT, w: i32, h: i32, dpi: u32, screens: &[(RECT, u32)]) -> RECT {
    let left = r.left + (r.right - r.left - w) / 2;
    let top = r.top;
    let at = |left, top| RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    };
    let proposed = at(left, top);
    if dominant_dpi(proposed, dpi, screens) == dpi {
        return proposed;
    }
    let Some((target, _)) = dominant(r, screens) else {
        return proposed;
    };
    let dx = left.clamp(target.left, (target.right - w).max(target.left)) - left;
    let dy = top.clamp(target.top, (target.bottom - h).max(target.top)) - top;
    let distance = dx.abs().max(dy.abs()).max(1);
    let shifted = |step| at(left + dx * step / distance, top + dy * step / distance);
    let (mut low, mut high) = (0, distance);
    while high - low > 1 {
        let mid = (low + high) / 2;
        if dominant_dpi(shifted(mid), dpi, screens) == dpi {
            high = mid;
        } else {
            low = mid;
        }
    }
    shifted(high)
}

#[derive(Clone)]
struct Screen {
    name: String,
    work: RECT,
}

fn screen(handle: HMONITOR) -> Option<Screen> {
    unsafe {
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(handle, &mut info.monitorInfo) == 0 {
            return None;
        }
        Some(Screen {
            name: String::from_utf16_lossy(&info.szDevice)
                .trim_end_matches('\0')
                .into(),
            work: info.monitorInfo.rcWork,
        })
    }
}

struct Placement {
    display: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    maximized: bool,
}

impl Placement {
    fn capture(screen: &Screen, r: RECT) -> Self {
        Self {
            display: screen.name.clone(),
            x: r.left - screen.work.left,
            y: r.top - screen.work.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            maximized: false,
        }
    }
    fn encode(&self) -> String {
        format!(
            "{} {} {} {} {} {}",
            self.display, self.x, self.y, self.width, self.height, self.maximized
        )
    }
    fn parse(data: &str) -> Option<Self> {
        let mut fields = data.split_whitespace();
        let p = Self {
            display: fields.next()?.into(),
            x: fields.next()?.parse().ok()?,
            y: fields.next()?.parse().ok()?,
            width: fields.next()?.parse().ok()?,
            height: fields.next()?.parse().ok()?,
            maximized: fields.next()?.parse().ok()?,
        };
        (p.width > 0 && p.height > 0).then_some(p)
    }
    fn bounds(&self, screens: &[Screen]) -> Option<RECT> {
        let work = screens
            .iter()
            .find(|s| s.name == self.display)
            .or_else(|| screens.first())?
            .work;
        let width = self.width.min(work.right - work.left);
        let height = self.height.min(work.bottom - work.top);
        let left = work
            .left
            .saturating_add(self.x)
            .clamp(work.left, work.right - width);
        let top = work
            .top
            .saturating_add(self.y)
            .clamp(work.top, work.bottom - height);
        Some(RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        })
    }
}

pub fn save(window: HWND, dir: &Path) {
    unsafe {
        let handle = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let Some(display) = screen(handle) else {
            return;
        };
        let mut rect = std::mem::zeroed();
        let mut zoomed = IsZoomed(window) != 0;
        if zoomed || IsIconic(window) != 0 {
            // WINDOWPLACEMENT uses workspace coordinates for a normal top-level window.
            let mut state: WINDOWPLACEMENT = std::mem::zeroed();
            state.length = size_of::<WINDOWPLACEMENT>() as u32;
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetWindowPlacement(window, &mut state) == 0
                || GetMonitorInfoW(handle, &mut info) == 0
            {
                return;
            }
            zoomed |= state.flags & WPF_RESTORETOMAXIMIZED != 0;
            rect = state.rcNormalPosition;
            OffsetRect(
                &mut rect,
                display.work.left - info.rcMonitor.left,
                display.work.top - info.rcMonitor.top,
            );
        } else if GetWindowRect(window, &mut rect) == 0 {
            return;
        }
        let mut placement = Placement::capture(&display, rect);
        placement.maximized = zoomed;
        if fs::create_dir_all(dir).is_ok() {
            let _ = fs::write(dir.join("window.txt"), placement.encode());
        }
    }
}

pub fn load(dir: &Path) -> Option<(RECT, bool)> {
    unsafe extern "system" fn collect(handle: HMONITOR, _: HDC, _: *mut RECT, data: isize) -> i32 {
        if let Some(item) = screen(handle) {
            unsafe {
                (*(data as *mut Vec<Screen>)).push(item);
            }
        }
        1
    }
    unsafe {
        let mut screens = Vec::<Screen>::new();
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect),
            (&mut screens as *mut Vec<Screen>) as isize,
        );
        let placement = Placement::parse(&fs::read_to_string(dir.join("window.txt")).ok()?)?;
        Some((placement.bounds(&screens)?, placement.maximized))
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static MODEL_DPI: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

pub(super) fn monitors() -> Vec<(RECT, u32)> {
    #[cfg(test)]
    if let Some(dpi) = MODEL_DPI.get() {
        return vec![(
            RECT {
                left: -100000,
                top: -100000,
                right: 100000,
                bottom: 100000,
            },
            dpi as u32,
        )];
    }
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _: HDC,
        bounds: *mut RECT,
        data: isize,
    ) -> i32 {
        unsafe {
            let (mut dpi, mut y) = (0, 0);
            if GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut y) >= 0 && dpi != 0 {
                (*(data as *mut Vec<(RECT, u32)>)).push((*bounds, dpi));
            }
        }
        1
    }
    let mut screens = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect),
            (&mut screens as *mut Vec<_>) as isize,
        );
    }
    screens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_near_the_top_of_an_offset_display_does_not_switch_back() {
        let screens = [
            (
                RECT {
                    left: -1920,
                    top: 0,
                    right: 0,
                    bottom: 1080,
                },
                96,
            ),
            (
                RECT {
                    left: 0,
                    top: 200,
                    right: 1920,
                    bottom: 1280,
                },
                120,
            ),
        ];
        let r = RECT {
            left: -479,
            top: 200,
            right: 481,
            bottom: 720,
        };
        assert_eq!(dominant_dpi(r, 96, &screens), 120);
        let scaled = resized(r, 1200, 650, 120, &screens);
        assert_eq!(dominant_dpi(scaled, 120, &screens), 120);
        assert!(scaled.top >= 200);
    }

    #[test]
    fn moving_settings_switches_only_after_the_area_tie_in_either_direction() {
        let screens = [
            (
                RECT {
                    left: -2000,
                    top: 0,
                    right: 0,
                    bottom: 1500,
                },
                120,
            ),
            (
                RECT {
                    left: 0,
                    top: 0,
                    right: 2000,
                    bottom: 1500,
                },
                96,
            ),
        ];
        let mut dpi = 120;
        // The user can grab either edge of the title bar across the boundary.
        for (left, expected) in [
            (-510, 120),
            (-500, 120),
            (-490, 96),
            (-500, 96),
            (-510, 120),
        ] {
            let rect = RECT {
                left,
                top: 100,
                right: left + 1000,
                bottom: 800,
            };
            dpi = dominant_dpi(rect, dpi, &screens);
            assert_eq!(dpi, expected);
        }
    }

    #[test]
    fn restart_follows_the_display_and_fits_after_disconnect() {
        let laptop = Screen {
            name: "laptop".into(),
            work: RECT {
                left: 40,
                top: 30,
                right: 900,
                bottom: 690,
            },
        };
        let mut external = Screen {
            name: "external".into(),
            work: RECT {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1080,
            },
        };
        let saved = Placement::capture(
            &external,
            RECT {
                left: -1800,
                top: 100,
                right: -600,
                bottom: 900,
            },
        );
        let restored = Placement::parse(&saved.encode()).unwrap();
        external.work.left = 1000;
        external.work.right = 2920;
        let r = restored.bounds(&[laptop.clone(), external]).unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (1120, 100, 2320, 900));
        let r = restored.bounds(&[laptop]).unwrap();
        assert!(r.left >= 40 && r.top >= 30 && r.right <= 900 && r.bottom <= 690);
        assert!(r.right - r.left >= 690 && r.bottom - r.top >= 440);
    }
}
