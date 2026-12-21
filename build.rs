#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;
#[path = "src/version_info.rs"]
mod version_info;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=src/version_info.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let res = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("audio-sink.res");
    let mut data = icon::windows_resource(&[16, 20, 24, 32, 40, 48, 64, 256]);
    icon::resource(&mut data, 16, 1, 0x0030, &version_info::data(&std::env::var("CARGO_PKG_VERSION").unwrap()));
    std::fs::write(&res, data).unwrap();
    println!("cargo:rustc-link-arg-bins={}", res.display());
}
