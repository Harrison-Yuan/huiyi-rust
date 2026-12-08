#!/usr/bin/env bash
# 在只有 Command Line Tools、没有完整 Xcode 的 Mac 上，ScreenCaptureKit 的 Swift 桥接库
# 需要显式链接 Swift 兼容库，并在运行时找到 Swift 标准库。这个脚本把路径补进 RUSTFLAGS 后再调用 cargo。
set -euo pipefail

developer_dir="$(xcode-select -p)"
compat_dir=""

for candidate in \
  "$developer_dir/usr/lib/swift/macosx" \
  "$developer_dir/Toolchains/XcodeDefault.xctoolchain/usr/lib/swift/macosx"
do
  if [[ -f "$candidate/libswiftCompatibility56.a" ]]; then
    compat_dir="$candidate"
  fi
done

flags=""
if [[ -n "$compat_dir" ]]; then
  flags="$flags -L $compat_dir -lswiftCompatibility56 -lswiftCompatibilityConcurrency"
fi
# 运行时用 macOS 自带的 Swift 标准库；不要指向 Command Line Tools 里的旧版本，
# 否则会和系统 Swift 重复加载。
flags="$flags -C link-arg=-Wl,-rpath,/usr/lib/swift"
export RUSTFLAGS="${RUSTFLAGS:-}$flags"
export DYLD_FALLBACK_LIBRARY_PATH="/usr/lib/swift${DYLD_FALLBACK_LIBRARY_PATH:+:$DYLD_FALLBACK_LIBRARY_PATH}"

exec cargo "$@"
