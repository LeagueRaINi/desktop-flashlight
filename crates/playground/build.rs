fn main() {
    // Common Controls v6 (SetWindowSubclass, themed ListView) and per-monitor-v2 DPI awareness, like Explorer.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest::embed_manifest(embed_manifest::new_manifest("DesktopFlashlight.Playground"))
            .expect("unable to embed manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
