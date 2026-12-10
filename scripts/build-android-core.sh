#!/usr/bin/env bash
# Kompiluje rdzeń Prometh na Androida i generuje powiązania Kotlin.
# Wymaga: Rust, cargo-ndk (`cargo install cargo-ndk`), Android NDK w ANDROID_NDK_HOME.
# Uruchamiane automatycznie w GitHub Actions; lokalnie — przed `./gradlew assembleDebug`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

: "${ANDROID_NDK_HOME:?Ustaw ANDROID_NDK_HOME na katalog Android NDK}"

# x86_64 to emulatory na komputerze (BlueStacks, Android Studio). Część z nich
# zgłasza instrukcje AVX2, których system gościa nie obsługuje — kryptografia
# krzywych (curve25519-dalek, używana przez Tor) wybiera wtedy wersję AVX2
# i proces ginie. Wersja bez wektorów działa wszędzie; na telefonach (ARM)
# nic się nie zmienia.
# (build-apk.sh ustawia flagi sam — razem z usuwaniem ścieżek komputera.)
if [ -z "${PROMETH_RUSTFLAGS_SET:-}" ]; then
  export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS='--cfg curve25519_dalek_backend="serial"'
fi

echo "==> Kompilacja libprometh_ffi.so (arm64-v8a, armeabi-v7a, x86_64)"
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 26 \
  -o android/app/src/main/jniLibs \
  build --release -p prometh-ffi --lib

echo "==> Generowanie powiązań Kotlin (UniFFI)"
# Wersja debug: wydanie ma przycięte symbole, a z nimi metadane UniFFI.
cargo build -p prometh-ffi
case "$(uname -s)" in
  Darwin) HOST_LIB=${CARGO_TARGET_DIR:-target}/debug/libprometh_ffi.dylib ;;
  *)      HOST_LIB=${CARGO_TARGET_DIR:-target}/debug/libprometh_ffi.so ;;
esac
rm -rf android/app/src/generated/kotlin
cargo run -p prometh-ffi --bin uniffi-bindgen -- generate \
  --library "$HOST_LIB" --language kotlin \
  --out-dir android/app/src/generated/kotlin --no-format

# UniFFI wywołuje Reference.reachabilityFence, której nie ma przed Androidem 9
# (API 28) — na Androidzie 8 aplikacja padała przy pierwszym przekazaniu obiektu
# do rdzenia. Zamieniamy ją na odpowiednik działający od API 26.
BINDINGS=$(find android/app/src/generated/kotlin -name '*.kt')
sed -i.bak 's/java\.lang\.ref\.Reference\.reachabilityFence(/io.github.pioterbee.prometh.ReachabilityCompat.fence(/g' $BINDINGS
rm -f $(find android/app/src/generated/kotlin -name '*.bak')
if grep -q 'java.lang.ref.Reference.reachabilityFence' $BINDINGS; then
  echo "Nie udało się zastąpić reachabilityFence" >&2
  exit 1
fi

echo "==> Gotowe"
