fn main() {
    // 只装了 Command Line Tools 的机器上，Swift 兼容库不在默认搜索路径里；
    // screencapturekit 的 Swift 桥接需要它，否则单测可执行文件链接失败。
    #[cfg(target_os = "macos")]
    {
        let clt = "/Library/Developer/CommandLineTools/usr/lib/swift/macosx";
        if std::path::Path::new(clt).is_dir() {
            println!("cargo:rustc-link-search=native={clt}");
        }
    }
}
