#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let res = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("audio-sink.res");
    std::fs::write(&res, icon::windows_resource(&[16, 20, 24, 32, 40, 48, 64, 256])).unwrap();
    println!("cargo:rustc-link-arg-bins={}", res.display());
}
