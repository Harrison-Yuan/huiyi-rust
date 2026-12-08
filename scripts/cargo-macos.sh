#!/usr/bin/env bash
# 在只有 Command Line Tools、没有完整 Xcode 的 Mac 上，ScreenCaptureKit 的 Swift 桥接库
# 需要显式链接 Swift 兼容库。这个脚本把搜索路径补进 RUSTFLAGS 后再调用 cargo。
set -euo pipefail

developer_dir="$(xcode-select -p)"
for candidate in \
  "$developer_dir/usr/lib/swift/macosx" \
  "$developer_dir/Toolchains/XcodeDefault.xctoolchain/usr/lib/swift/macosx"
do
  if [[ -d "$candidate" ]]; then
    export RUSTFLAGS="${RUSTFLAGS:-} -L $candidate -lswiftCompatibility56 -lswiftCompatibilityConcurrency"
    break
  fi
done

exec cargo "$@"
