#!/bin/sh
# Build the test app: ./build.sh [ABI …]   (default: arm64-v8a, for phones; the emulator needs x86_64)
# Needs ANDROID_HOME with an NDK (ANDROID_NDK_HOME, or the newest one in ndk/), Rust with the Android targets, and Gradle.
set -e
cd "$(dirname "$0")"
NDK=${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}
BIN=$(echo "$NDK"/toolchains/llvm/prebuilt/*/bin)
[ $# -gt 0 ] || set -- arm64-v8a
rm -rf app/src/main/jniLibs
for abi in "$@"; do
  case $abi in arm64-v8a) t=aarch64 ;; x86_64) t=x86_64 ;; *) echo "unknown ABI $abi"; exit 1 ;; esac
  up=$(echo $t | tr a-z A-Z)
  env "CC_${t}_linux_android=$BIN/$t-linux-android26-clang" "AR_${t}_linux_android=$BIN/llvm-ar" "CARGO_TARGET_${up}_LINUX_ANDROID_LINKER=$BIN/$t-linux-android26-clang" \
    cargo build --release --locked --lib --manifest-path rust/Cargo.toml --target $t-linux-android
  mkdir -p app/src/main/jniLibs/$abi
  cp "${CARGO_TARGET_DIR:-rust/target}/$t-linux-android/release/libcorvax_test.so" app/src/main/jniLibs/$abi/
done
gradle -q assembleDebug
ls -l app/build/outputs/apk/debug/app-debug.apk
