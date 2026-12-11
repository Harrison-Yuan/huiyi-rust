fn main() {
    // 只装 Command Line Tools（没装完整 Xcode）时，Swift 兼容库不在默认搜索路径里，
    // screencapturekit 的 Swift 桥接会因此链接失败；目录存在时补一个搜索路径。
    #[cfg(target_os = "macos")]
    {
        let clt = "/Library/Developer/CommandLineTools/usr/lib/swift/macosx";
        if std::path::Path::new(clt).is_dir() {
            println!("cargo:rustc-link-search=native={clt}");
        }
    }
    tauri_build::build()
}
