//! Gives the exe its icon, version details and manifest.

#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    // Only a Windows exe can carry any of this.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    // These are only needed for rare file formats and for updates, so don't let them slow down
    // every start.
    for dll in ["mfplat.dll", "mfreadwrite.dll", "winhttp.dll"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");

    let folder = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let save = |name: String, sizes: &[usize], style: usize| {
        let path = folder.join(name);
        std::fs::write(&path, ico(sizes, style)).unwrap();
        path.to_str().unwrap().to_string()
    };
    let mut resource = winresource::WindowsResource::new();
    // The first one is what Windows shows for the exe. The others are for pins on the taskbar.
    resource.set_icon(&save("app.ico".into(), &[16, 20, 24, 32, 40, 48, 64, 128, 256], 0));
    for style in 0..icon::STYLES.len() {
        let path = save(format!("style{style}.ico"), &[16, 20, 24, 32, 40, 48, 64], style);
        resource.set_icon_with_id(&path, &(icon::RESOURCE + style).to_string());
    }
    resource
        .set("ProductName", "Eternal Voice")
        .set("FileDescription", "Eternal Voice")
        .set("CompanyName", "eternal-desires")
        .set("LegalCopyright", "Copyright 2026 eternal-desires")
        .set("OriginalFilename", "EternalVoice.exe")
        .set("InternalName", "eternal-voice")
        .set_manifest(MANIFEST)
        .compile()
        .unwrap();
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
</assembly>"#;

/// Packs the icon at several sizes into one .ico file.
fn ico(sizes: &[usize], style: usize) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| bitmap(s, style)).collect();
    let mut out = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len();
    for (&size, image) in sizes.iter().zip(&images) {
        // 256 is written as 0.
        out.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((image.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += image.len();
    }
    out.extend(images.concat());
    out
}

/// A 32-bit DIB: BGRA, bottom row first, followed by an unused 1-bit mask.
fn bitmap(size: usize, style: usize) -> Vec<u8> {
    let rgba = icon::render_style(size, false, style);
    let mut out = Vec::new();
    for v in [40, size as u32, size as u32 * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for row in rgba.chunks_exact(size * 4).rev() {
        for p in row.chunks_exact(4) {
            out.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    out.extend(vec![0u8; size.div_ceil(32) * 4 * size]);
    out
}
