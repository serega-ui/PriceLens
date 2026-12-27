use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};

fn pixels_16(icon: HICON) -> [u32; 256] {
    unsafe {
        let mut info = std::mem::zeroed();
        assert_ne!(GetIconInfo(icon, &mut info), 0);
        let mut pixels = [0; 256];
        let bytes = GetBitmapBits(info.hbmColor, 1024, pixels.as_mut_ptr().cast());
        DeleteObject(info.hbmMask);
        DeleteObject(info.hbmColor);
        DestroyIcon(icon);
        assert_eq!(bytes, 1024);
        pixels
    }
}

#[test]
fn shortcuts_can_extract_the_first_icon_from_pricelens() {
    let exe: Vec<_> = std::ffi::OsStr::new(env!("CARGO_BIN_EXE_pricelens"))
        .encode_wide()
        .chain([0])
        .collect();
    let extract = |index, size| unsafe {
        let mut icon = null_mut();
        assert_eq!(
            PrivateExtractIconsW(exe.as_ptr(), index, size, size, &mut icon, null_mut(), 1, 0),
            1,
            "EXE icon at {size}px"
        );
        assert!(!icon.is_null());
        icon
    };
    for size in [20, 24, 28, 32, 48, 256] {
        unsafe { DestroyIcon(extract(0, size)) };
    }
    for (index, png) in [
        (
            0,
            include_bytes!("../assets/icons/c-16.png").as_slice(),
        ),
        (
            1,
            include_bytes!("../assets/icons/c-pause-16.png").as_slice(),
        ),
    ] {
        let reference = unsafe {
            CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, 16, 16, 0)
        };
        assert_eq!(pixels_16(extract(index, 16)), pixels_16(reference));
    }
}
