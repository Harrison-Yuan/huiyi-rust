fn main() {
    // 只装 Command Line Tools（没装完整 Xcode）时，Swift 兼容库不在默认搜索路径里，
    // screencapturekit 的 Swift 桥接会因此链接失败；目录存在时补一个搜索路径。
    #[cfg(target_os = "macos")]
    {
        let clt = "/Library/Developer/CommandLineTools/usr/lib/swift/macosx";
        if std::path::Path::new(clt).is_dir() {
            println!("cargo:rustc-link-search=native={clt}");
        }
        // 打包出的 .app 引用的是 /usr/lib/swift 绝对路径，但 `cargo tauri dev` 直接跑
        // target/debug 里的可执行文件，那里是 @rpath/libswiftCore.dylib，不给 rpath 起不来。
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,/usr/lib/swift");
    }
    tauri_build::build()
}
