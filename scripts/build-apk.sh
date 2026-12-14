#!/usr/bin/env bash
# Powtarzalna kompilacja APK (TS-9): te same źródła → te same bajty,
# niezależnie od komputera i katalogu, w którym się buduje.
#
# Przypięte: Rust (rust-toolchain.toml), Android NDK (niżej), Gradle (wrapper),
# wtyczki i biblioteki (Gradle, Cargo.lock), JDK 17 (CI).
#
# Użycie: scripts/build-apk.sh [dodatkowe zadania Gradle, np. testDebugUnitTest]
# Wynik: android/app/build/outputs/apk/debug/*.apk + SHA256SUMS
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

NDK_VERSION="27.3.13750724"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
: "${SDK:?Ustaw ANDROID_HOME na katalog Android SDK}"
export ANDROID_NDK_HOME="$SDK/ndk/$NDK_VERSION"
export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
if [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo "==> Instalacja Android NDK $NDK_VERSION"
  yes | "$SDK/cmdline-tools/latest/bin/sdkmanager" --install "ndk;$NDK_VERSION" > /dev/null
fi

# Stały katalog kompilacji, niezależny od miejsca, w którym leżą źródła:
# biblioteki w C (SQLCipher, OpenSSL) zapisują ścieżki swojego katalogu
# kompilacji w pliku wynikowym.
export CARGO_TARGET_DIR="${PROMETH_TARGET_DIR:-/tmp/prometh-build}"

# Ścieżki komputera budującego nie mogą trafić do biblioteki (komunikaty
# błędów, informacje o plikach źródłowych).
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
RUSTUP_HOME_DIR="${RUSTUP_HOME:-$HOME/.rustup}"
REMAP="--remap-path-prefix=$ROOT=/prometh --remap-path-prefix=$CARGO_HOME_DIR=/cargo --remap-path-prefix=$RUSTUP_HOME_DIR=/rustup --remap-path-prefix=$CARGO_TARGET_DIR=/build"
# Kod C (OpenSSL, SQLCipher) budowany jest w katalogu kompilacji. Flagi C
# trafiają dosłownie do biblioteki (OpenSSL zapisuje wiersz kompilatora),
# więc nie mogą zawierać ścieżek zależnych od komputera — tylko stały katalog.
CMAP="-ffile-prefix-map=$CARGO_TARGET_DIR=/build"
for t in aarch64_linux_android armv7_linux_androideabi x86_64_linux_android; do
  export "CFLAGS_$t=$CMAP"
  export "CXXFLAGS_$t=$CMAP"
done
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="$REMAP"
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_RUSTFLAGS="$REMAP"
# x86_64: dodatkowo kryptografia bez AVX2 (BlueStacks) — zob. build-android-core.sh.
export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="$REMAP --cfg curve25519_dalek_backend=\"serial\""
export PROMETH_RUSTFLAGS_SET=1

# Kod wersji z historii gita: ten sam commit → ten sam numer, kolejne
# commity na main → rosnące numery (aktualizacje się instalują).
# Wymaga pełnej historii (actions/checkout z fetch-depth: 0).
export PROMETH_VERSION_CODE="${PROMETH_VERSION_CODE:-$(( 100 + $(git rev-list --count HEAD) ))}"
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
echo "==> Kod wersji $PROMETH_VERSION_CODE, czas źródeł $SOURCE_DATE_EPOCH"

./scripts/build-android-core.sh

# Wariant: debug (wersja testowa, klucz testowy z repozytorium) albo release
# (wydanie, klucz z PROMETH_KEYSTORE — zob. .github/workflows/wydanie.yml).
VARIANT="${PROMETH_VARIANT:-debug}"
case "$VARIANT" in
  debug) TASK=assembleDebug ;;
  release) TASK=assembleRelease ;;
  *) echo "Nieznany wariant: $VARIANT" >&2; exit 1 ;;
esac

cd android
./gradlew --no-daemon "$TASK" "$@"
cd "app/build/outputs/apk/$VARIANT"
sha256sum *.apk | tee SHA256SUMS
