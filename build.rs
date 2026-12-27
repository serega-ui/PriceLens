use std::{env, fs, path::PathBuf, process::Command};

#[path = "src/icon/resource.rs"]
mod resource;
use resource::Icon;

// Win32 .res records with numeric type/name, neutral language and DWORD alignment.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32_u32.to_le_bytes());
    for word in [0xffff, kind, 0xffff, id, 0, 0, 0, 0, 0, 0, 0, 0] {
        out.extend(word.to_le_bytes());
    }
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]); // Required empty .res header.
    // Tesseract opens model filenames with narrow C APIs, including in Unicode profiles.
    println!("cargo:rerun-if-changed=assets/pricelens.manifest");
    resource(&mut res, 24, 1, include_bytes!("assets/pricelens.manifest"));
    let mut image_id = 0_u16;
    for (group_id, path) in [
        (Icon::PriceLens, "assets/pricelens.ico"),
        (Icon::Paused, "assets/pricelens-pause.ico"),
    ] {
        println!("cargo:rerun-if-changed={path}");
        let ico = fs::read(path).unwrap();
        let count = u16::from_le_bytes(ico[4..6].try_into().unwrap()) as usize;
        let mut group = ico[..6].to_vec();
        // RT_GROUP_ICON replaces each ICO file offset with an RT_ICON resource ID.
        for entry in ico[6..6 + 16 * count].chunks_exact(16) {
            let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            image_id += 1;
            resource(&mut res, 3, image_id, &ico[offset..offset + size]);
            group.extend(&entry[..12]);
            group.extend(image_id.to_le_bytes());
        }
        resource(&mut res, 14, group_id as u16, &group);
    }

    // Rust's self-contained Windows GNU linker needs COFF, not a .res file.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("icons.res"), res).unwrap();
    let cvtres = PathBuf::from(env::var_os("SystemRoot").unwrap())
        .join(r"Microsoft.NET\Framework64\v4.0.30319\cvtres.exe");
    let status = Command::new(cvtres)
        .current_dir(&out)
        .args(["/NOLOGO", "/MACHINE:X64", "/OUT:icons.obj", "icons.res"])
        .status()
        .expect("Windows 11 x64 .NET Framework cvtres.exe");
    assert!(status.success(), "cvtres failed: {status}");
    println!("cargo:rustc-link-arg={}", out.join("icons.obj").display());
}
