#!/bin/sh
# Build the app: ./build.sh [ABI …]   (default: arm64-v8a and armeabi-v7a, for phones; the emulator needs x86_64)
# Needs ANDROID_HOME with an NDK (ANDROID_NDK_HOME, or the newest one in ndk/), Rust with the Android targets, and Gradle.
set -e
cd "$(dirname "$0")"
NDK=${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}
BIN=$(echo "$NDK"/toolchains/llvm/prebuilt/*/bin)
[ $# -gt 0 ] || set -- arm64-v8a armeabi-v7a
rm -rf app/src/main/jniLibs
for abi in "$@"; do
  case $abi in
    arm64-v8a) t=aarch64-linux-android; cc=$t ;;
    armeabi-v7a) t=armv7-linux-androideabi; cc=armv7a-linux-androideabi ;;      # cheap phones with a 32-bit Android
    x86_64) t=x86_64-linux-android; cc=$t ;;
    *) echo "unknown ABI $abi"; exit 1 ;;
  esac
  u=$(echo $t | tr - _)
  env "CC_$u=$BIN/${cc}26-clang" "AR_$u=$BIN/llvm-ar" "CARGO_TARGET_$(echo $u | tr a-z A-Z)_LINKER=$BIN/${cc}26-clang" \
    cargo build --release --locked --lib --manifest-path rust/Cargo.toml --target $t
  mkdir -p app/src/main/jniLibs/$abi
  cp "${CARGO_TARGET_DIR:-rust/target}/$t/release/libcorvax_android.so" app/src/main/jniLibs/$abi/
done
gradle -q assembleRelease $GRADLE_ARGS
ls -l app/build/outputs/apk/release/*.apk
