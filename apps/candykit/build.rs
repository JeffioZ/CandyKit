//! Embeds the shared Windows manifest (comctl v6 + PerMonitorV2 DPI), the app
//! icon, and Windows version resources.

mod build_version;
use build_version::version_parts;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }
    // Build number = git commit count: the SAME commit yields the same
    // number locally and on CI (the local counter file could never continue
    // into GitHub's history), every new commit increments it, and an env
    // override stays available for manual control. Source tarballs without
    // .git simply carry no suffix.
    let build_num = match std::env::var("CANDYKIT_BUILD_NUMBER") {
        Ok(provided) => Some(provided.trim().to_string()),
        Err(_) => std::process::Command::new("git")
            .args(["rev-list", "--count", "HEAD"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|count| !count.is_empty() && count.chars().all(|c| c.is_ascii_digit())),
    };
    if let Some(build_num) = build_num {
        println!("cargo:rustc-env=CANDYKIT_BUILD={build_num}");
    }
    println!("cargo:rerun-if-env-changed=CANDYKIT_BUILD_NUMBER");
    // Resolve Git paths through git so linked worktrees and packed refs work.
    for input in ["HEAD", "packed-refs"] {
        if let Ok(out) = std::process::Command::new("git")
            .args(["rev-parse", "--git-path", input])
            .output()
            && out.status.success()
        {
            let path = String::from_utf8_lossy(&out.stdout);
            if std::path::Path::new(path.trim()).exists() {
                println!("cargo:rerun-if-changed={}", path.trim());
            }
        }
    }
    if let Ok(out) = std::process::Command::new("git")
        .args(["symbolic-ref", "-q", "HEAD"])
        .output()
        && out.status.success()
    {
        let reference = String::from_utf8_lossy(&out.stdout);
        if let Ok(path) = std::process::Command::new("git")
            .args(["rev-parse", "--git-path", reference.trim()])
            .output()
            && path.status.success()
        {
            let ref_path = String::from_utf8_lossy(&path.stdout);
            let ref_path = ref_path.trim();
            if std::path::Path::new(ref_path).exists() {
                println!("cargo:rerun-if-changed={ref_path}");
            }
        }
    }

    // Release builds pass the tag-derived version; local builds fall back to
    // the crate version.
    let version =
        std::env::var("CANDYKIT_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string());

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("../../build/windows/icons/app.ico");
    // Theme-specific tray icon resource IDs (3 = dark strokes for light
    // taskbar, 4 = light strokes for dark taskbar) and dark-mode window icon
    // (5 = charcoal plate + ice-cobalt core for WM_SETICON on dark taskbar).
    resource.set_icon_with_id("../../build/windows/icons/tray-dark.ico", "3");
    resource.set_icon_with_id("../../build/windows/icons/tray-light.ico", "4");
    resource.set_icon_with_id("../../build/windows/icons/app-dark.ico", "5");
    resource.set_manifest_file("../../build/windows/manifest.xml");

    let original_filename = "CandyKit-x64.exe";
    let numeric = numeric_version(&version);
    resource.set("CompanyName", "JeffioZ");
    resource.set("FileDescription", "CandyKit");
    resource.set("FileVersion", &numeric);
    resource.set("InternalName", "CandyKit");
    resource.set("LegalCopyright", "Copyright (C) 2026 JeffioZ");
    resource.set("OriginalFilename", original_filename);
    resource.set("ProductName", "CandyKit");
    resource.set("ProductVersion", &version);
    // Fixed numeric FILEVERSION/PRODUCTVERSION exclude SemVer labels/metadata.
    let parts = version_parts(&version);
    let packed = (u64::from(parts[0]) << 48)
        | (u64::from(parts[1]) << 32)
        | (u64::from(parts[2]) << 16)
        | u64::from(parts[3]);
    resource.set_version_info(winresource::VersionInfo::FILEVERSION, packed);
    resource.set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed);

    extract_notify_png("../../build/windows/icons/app.ico");

    if let Err(err) = resource.compile() {
        panic!("winresource failed: {err}");
    }
    println!("cargo:rerun-if-env-changed=CANDYKIT_VERSION");
    println!("cargo:rerun-if-changed=build.rs");
    // Git inputs above track the counter. Ordinary source edits do not
    // change resources and must not rerun the resource compiler.
    println!("cargo:rerun-if-changed=build_version.rs");
    println!("cargo:rerun-if-changed=../../build/windows/manifest.xml");
    println!("cargo:rerun-if-changed=../../build/windows/icons/app.ico");
    println!("cargo:rerun-if-changed=../../build/windows/icons/app-dark.ico");
    println!("cargo:rerun-if-changed=../../build/windows/icons/tray-dark.ico");
    println!("cargo:rerun-if-changed=../../build/windows/icons/tray-light.ico");
}

/// Extracts the 256×256 PNG frame from `app.ico` into `$OUT_DIR/notify-icon.png`
/// so Windows 10/11 toast headers (`AppUserModelId\...\IconUri`) can render a
/// crisp CandyKit app icon instead of the default generic placeholder glyph.
fn extract_notify_png(ico_path: &str) {
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set");
    let dst = std::path::Path::new(&out_dir).join("notify-icon.png");
    let bytes = std::fs::read(ico_path).expect("failed to read app.ico");
    assert!(bytes.len() >= 6, "app.ico header truncated");
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let mut png: Option<&[u8]> = None;
    for i in 0..count {
        let entry = 6 + i * 16;
        if entry + 16 > bytes.len() {
            break;
        }
        let w = bytes[entry];
        let h = bytes[entry + 1];
        let size = u32::from_le_bytes([
            bytes[entry + 8],
            bytes[entry + 9],
            bytes[entry + 10],
            bytes[entry + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            bytes[entry + 12],
            bytes[entry + 13],
            bytes[entry + 14],
            bytes[entry + 15],
        ]) as usize;
        if w == 0
            && h == 0
            && offset
                .checked_add(size)
                .is_some_and(|end| end <= bytes.len())
            && bytes[offset..].starts_with(b"\x89PNG\r\n\x1a\n")
        {
            png = Some(&bytes[offset..offset + size]);
            break;
        }
    }
    let frame = png.expect("256x256 PNG frame missing from app.ico");
    let unchanged = std::fs::read(&dst).is_ok_and(|cur| cur == frame);
    if !unchanged {
        std::fs::write(&dst, frame).expect("failed to write notify-icon.png");
    }
}

/// "1.2.3-beta" → "1.2.3.0".
fn numeric_version(version: &str) -> String {
    let parts = version_parts(version);
    format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], parts[3])
}
