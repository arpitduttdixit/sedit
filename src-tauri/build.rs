fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=permission.m");
        cc::Build::new()
            .file("permission.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("permission");
        println!("cargo:rustc-link-lib=framework=AVFoundation");
    }
    tauri_build::build()
}
