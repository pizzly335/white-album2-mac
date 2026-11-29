fn main() {
    println!("cargo:rerun-if-changed=src/mac_video.m");
    cc::Build::new()
        .file("src/mac_video.m")
        .flag("-O3")
        .flag("-fno-objc-arc")
        .flag("-Wno-deprecated-declarations")
        .compile("wa2_mac_video");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=CoreMedia");
    println!("cargo:rustc-link-lib=framework=CoreVideo");
}
