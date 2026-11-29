fn main() {
    println!("cargo:rerun-if-changed=src/mac_movie_audio.m");
    cc::Build::new()
        .file("src/mac_movie_audio.m")
        .flag("-O3")
        .flag("-fno-objc-arc")
        .flag("-Wno-deprecated-declarations")
        .compile("wa2_mac_movie_audio");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=CoreMedia");
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
}
