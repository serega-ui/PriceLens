use crate::{hover::Capture, overlay::ScreenPointer};
use pricelens::Frame;
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Threading::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy, PartialEq)]
pub struct Target {
    window: HWND,
    pub pointer: ScreenPointer,
    x: i32,
    y: i32,
    right: i32,
    bottom: i32,
}

fn is_steam(window: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut size = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok == 0 {
            return false;
        }
        let name = path[..size as usize]
            .rsplit(|&c| c == 92)
            .next()
            .unwrap_or_default();
        matches!(
            String::from_utf16_lossy(name).to_ascii_lowercase().as_str(),
            "steam.exe" | "steamwebhelper.exe"
        )
    }
}

pub fn active() -> Option<Target> {
    unsafe {
        let window = GetForegroundWindow();
        let mut p = std::mem::zeroed();
        let mut rect = std::mem::zeroed();
        if GetCursorPos(&mut p) == 0 {
            return None;
        }
        let screen = p;
        if window.is_null()
            || IsWindowVisible(window) == 0
            || IsIconic(window) != 0
            || GetAncestor(WindowFromPoint(p), GA_ROOT) != window
            || ScreenToClient(window, &mut p) == 0
            || GetClientRect(window, &mut rect) == 0
            || PtInRect(&rect, p) == 0
            || !is_steam(window)
            || [VK_PRIOR, VK_NEXT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_SPACE]
                .iter()
                .any(|&key| GetAsyncKeyState(i32::from(key)) < 0)
        {
            return None;
        }
        Some(Target {
            window,
            pointer: ScreenPointer::at(screen)?,
            x: p.x,
            y: p.y,
            right: rect.right,
            bottom: rect.bottom,
        })
    }
}

impl Target {
    fn uncovered(&self, area: &RECT) -> bool {
        unsafe {
            let mut other = GetWindow(self.window, GW_HWNDPREV);
            // Bound traversal in case the Z order changes during the check.
            for _ in 0..1024 {
                if other.is_null() {
                    return true;
                }
                if IsWindowVisible(other) != 0 && IsIconic(other) == 0 {
                    let mut bounds = std::mem::zeroed();
                    let mut overlap = std::mem::zeroed();
                    if GetWindowRect(other, &mut bounds) == 0 {
                        return false;
                    }
                    if IntersectRect(&mut overlap, area, &bounds) != 0 {
                        // Another Steam window can supply unrelated digits too.
                        // Keep the exception for click-through layered overlays.
                        let flags = WS_EX_TRANSPARENT | WS_EX_LAYERED;
                        let style = GetWindowLongW(other, GWL_EXSTYLE) as u32;
                        if style & flags != flags {
                            return false;
                        }
                    }
                }
                other = GetWindow(other, GW_HWNDPREV);
            }
            false
        }
    }

    pub fn capture(self) -> Option<Capture<Frame>> {
        let small = self.bounds(320, 36);
        let frame = self.capture_area(small)?.with_context(|| {
            let large = self.bounds(480, 72);
            if small == large {
                return None;
            }
            self.capture_area(large)
        })?;
        let region = frame.price_region()?;
        Some(Capture { frame, region })
    }

    pub fn unchanged(self, region: &Frame) -> bool {
        let x = self.x - region.pointer.0 as i32;
        let (above, below) = region.vertical_span();
        let y = self.y - above as i32;
        let right = x + region.width as i32;
        let bottom = self.y + below as i32;
        self.capture_area((x, y, right, bottom))
            .is_some_and(|frame| frame.pixels == region.pixels)
    }

    fn bounds(&self, dx: i32, dy: i32) -> (i32, i32, i32, i32) {
        let dx = self.pointer.pixels(dx);
        let dy = self.pointer.pixels(dy);
        (
            (self.x - dx).max(0),
            (self.y - dy).max(0),
            (self.x + dx + 1).min(self.right),
            (self.y + dy + 1).min(self.bottom),
        )
    }

    fn capture_area(self, (x, y, right, bottom): (i32, i32, i32, i32)) -> Option<Frame> {
        let width = right - x;
        let height = bottom - y;
        unsafe {
            // Chromium can render into a compositor surface invisible to the window DC.
            // Read only the visible client crop in physical desktop coordinates.
            let left = self.pointer.x - (self.x - x);
            let top = self.pointer.y - (self.y - y);
            let area = RECT {
                left,
                top,
                right: left + width,
                bottom: top + height,
            };
            if !self.uncovered(&area) {
                return None;
            }
            let source = GetDC(null_mut());
            if source.is_null() {
                return None;
            }
            let memory = CreateCompatibleDC(source);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..std::mem::zeroed()
                },
                ..std::mem::zeroed()
            };
            let mut data = null_mut();
            let bitmap = CreateDIBSection(source, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
            let mut frame = None;
            if !memory.is_null() && !bitmap.is_null() {
                let old = SelectObject(memory, bitmap);
                if !old.is_null()
                    && active() == Some(self)
                    && BitBlt(memory, 0, 0, width, height, source, left, top, SRCCOPY) != 0
                    && GdiFlush() != 0
                    && active() == Some(self)
                    && self.uncovered(&area)
                {
                    // Top-down 32-bit DIB, no row padding. Copy before releasing the bitmap.
                    let bytes = std::slice::from_raw_parts(
                        data.cast::<u8>(),
                        (width * height * 4) as usize,
                    );
                    let pixels = bytes
                        .chunks_exact(4)
                        .map(|p| ((p[0] as u16 + 2 * p[1] as u16 + p[2] as u16) / 4) as u8)
                        .collect();
                    frame = Some(Frame {
                        pixels,
                        width: width as usize,
                        pointer: ((self.x - x) as usize, (self.y - y) as usize),
                    });
                }
                SelectObject(memory, old);
            }
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(null_mut(), source);
            frame
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Stopped,
    Unknown,
}

// Settings can be in the foreground while Steam is minimized or still starting.
pub fn status() -> Status {
    match client_pid() {
        Ok(Some(_)) => Status::Running,
        Ok(None) => Status::Stopped,
        Err(()) => Status::Unknown,
    }
}

pub struct Client(std::os::windows::io::OwnedHandle);

impl Client {
    pub fn open() -> Option<Self> {
        use std::os::windows::io::FromRawHandle;
        let pid = client_pid().ok()??;
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            (!process.is_null())
                .then(|| Self(std::os::windows::io::OwnedHandle::from_raw_handle(process)))
        }
    }

    pub fn exited(&self) -> bool {
        use std::os::windows::io::AsRawHandle;
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) != WAIT_TIMEOUT }
    }
}

fn client_pid() -> Result<Option<u32>, ()> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    unsafe {
        let mut session = 0;
        if ProcessIdToSessionId(std::process::id(), &mut session) == 0 {
            return Err(());
        }
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(());
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..std::mem::zeroed()
        };
        let mut more = Process32FirstW(snapshot, &mut entry);
        let mut pid = if more == 0 { Err(()) } else { Ok(None) };
        while more != 0 {
            let name = entry
                .szExeFile
                .split(|&v| v == 0)
                .next()
                .unwrap_or_default();
            let mut owner = 0;
            if String::from_utf16_lossy(name).eq_ignore_ascii_case("steam.exe")
                && ProcessIdToSessionId(entry.th32ProcessID, &mut owner) != 0
                && owner == session
            {
                pid = Ok(Some(entry.th32ProcessID));
                break;
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        pid
    }
}
