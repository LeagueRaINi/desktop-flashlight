fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // Common Controls v6 and per-monitor-v2 DPI awareness.
        embed_manifest::embed_manifest(embed_manifest::new_manifest("DesktopFlashlight.Controller"))
            .expect("unable to embed manifest");
        // The app icon: shown for flashlight.exe in Explorer and used for the tray icon.
        embed_resource::compile("flashlight.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("unable to compile flashlight.rc");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=flashlight.rc");
    println!("cargo:rerun-if-changed=../../assets/icon/flashlight.ico");
}
