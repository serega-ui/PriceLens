use windows_sys::Win32::{
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{HICON, IMAGE_ICON, LoadImageW},
};

mod resource;
pub use resource::Icon;

impl Icon {
    // Each caller owns its size-specific handle and releases it with DestroyIcon.
    pub fn load(self, pixels: i32) -> HICON {
        unsafe {
            LoadImageW(
                GetModuleHandleW(std::ptr::null()),
                self as usize as *const u16,
                IMAGE_ICON,
                pixels,
                pixels,
                0,
            )
        }
    }
}

#[cfg(test)]
pub fn resource_and_size(icon: HICON) -> (u16, i32) {
    use windows_sys::Win32::{
        Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW},
        UI::WindowsAndMessaging::{GetIconInfoExW, ICONINFOEXW},
    };
    unsafe {
        let mut info = ICONINFOEXW {
            cbSize: size_of::<ICONINFOEXW>() as u32,
            ..std::mem::zeroed()
        };
        assert_ne!(GetIconInfoExW(icon, &mut info), 0);
        let mut image: BITMAP = std::mem::zeroed();
        let read = GetObjectW(
            info.hbmColor,
            size_of::<BITMAP>() as i32,
            (&raw mut image).cast(),
        );
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
        assert_ne!(read, 0);
        assert_eq!(image.bmWidth, image.bmHeight);
        (info.wResID, image.bmWidth)
    }
}
