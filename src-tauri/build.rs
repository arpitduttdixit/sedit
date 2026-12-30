fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=permission.m");
        println!("cargo:rerun-if-changed=restoration.m");
        println!("cargo:rustc-link-lib=framework=CoreML");
        cc::Build::new()
            .file("permission.m")
            .file("restoration.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("permission");
        println!("cargo:rustc-link-lib=framework=AVFoundation");
    }
    tauri_build::build()
}
