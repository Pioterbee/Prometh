#!/usr/bin/env bash
# Kompiluje rdzeń Prometh na Androida i generuje powiązania Kotlin.
# Wymaga: Rust, cargo-ndk (`cargo install cargo-ndk`), Android NDK w ANDROID_NDK_HOME.
# Uruchamiane automatycznie w GitHub Actions; lokalnie — przed `./gradlew assembleDebug`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

: "${ANDROID_NDK_HOME:?Ustaw ANDROID_NDK_HOME na katalog Android NDK}"

echo "==> Kompilacja libprometh_ffi.so (arm64-v8a, armeabi-v7a, x86_64)"
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 26 \
  -o android/app/src/main/jniLibs \
  build --release -p prometh-ffi --lib

echo "==> Generowanie powiązań Kotlin (UniFFI)"
# Wersja debug: wydanie ma przycięte symbole, a z nimi metadane UniFFI.
cargo build -p prometh-ffi
case "$(uname -s)" in
  Darwin) HOST_LIB=target/debug/libprometh_ffi.dylib ;;
  *)      HOST_LIB=target/debug/libprometh_ffi.so ;;
esac
rm -rf android/app/src/generated/kotlin
cargo run -p prometh-ffi --bin uniffi-bindgen -- generate \
  --library "$HOST_LIB" --language kotlin \
  --out-dir android/app/src/generated/kotlin --no-format

echo "==> Gotowe"
