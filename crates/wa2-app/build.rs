fn main() {
    println!("cargo:rerun-if-changed=src/mac_gamepad.m");
    cc::Build::new()
        .file("src/mac_gamepad.m")
        .flag("-O2")
        .flag("-fobjc-arc")
        .compile("wa2_mac_gamepad");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=GameController");
}
