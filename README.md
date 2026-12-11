# Prometh

Komunikator peer-to-peer bez serwera pośredniczącego. Wiadomości są szyfrowane end-to-end na telefonie nadawcy i odszyfrowywane dopiero na telefonie odbiorcy, a cała historia rozmów jest przechowywana wyłącznie na urządzeniu użytkownika.

> **Status:** wczesny etap rozwoju. Kod nie przeszedł jeszcze audytu bezpieczeństwa — nie używaj go do komunikacji, od której zależy czyjeś bezpieczeństwo.

## Założenia

- **Bez kont i numerów telefonu** — tożsamość to para kluczy wygenerowana na telefonie.
- **Bez serwera** — telefony łączą się bezpośrednio przez usługi cebulowe sieci Tor, a w pobliżu przez Bluetooth / Wi-Fi Direct.
- **Szyfrowanie end-to-end** — protokół Olm (Double Ratchet) z biblioteki [vodozemac](https://github.com/matrix-org/vodozemac).
- **Historia tylko na telefonie** — zaszyfrowana baza SQLCipher, klucz chroniony przez Android Keystore / iOS Keychain.
- **Łatwe dodawanie kontaktów** — kod QR przy spotkaniu albo jednorazowy link zaproszenia, weryfikacja numerem bezpieczeństwa.
- **Po polsku i po angielsku** — język telefonu (w Androidzie 13+ także osobno dla aplikacji: Ustawienia → Aplikacje → Prometh → Język); obsługa czytnika ekranu TalkBack.

## Tłumaczenia

Teksty interfejsu są w `android/app/src/main/res/values/strings.xml` (angielski, domyślny)
i `values-pl/strings.xml` (polski). Nowy język to nowy katalog `values-xx/` z tymi samymi
nazwami tekstów oraz wpis w `res/xml/locales_config.xml`. Komunikaty systemowe w rozmowach
(„Ania dodaje: Bartek”) tłumaczy rdzeń — `core/src/notice.rs`.

## Struktura

| Katalog | Zawartość |
| --- | --- |
| `core/` | Rdzeń w Ruście: tożsamość, zaproszenia, szyfrowanie, format ramek, baza, kolejka wysyłki |
| `ffi/` | Powiązania rdzenia dla Kotlina (UniFFI) |
| `android/` | Aplikacja na Androida (Kotlin, Jetpack Compose) |
| `scripts/` | Skrypty budowania |

## Wersja testowa

Każda zmiana w gałęzi `main` jest automatycznie budowana i publikowana w zakładce
[Releases](https://github.com/Pioterbee/Prometh/releases) jako **„Wersja testowa”** (plik `prometh-testowa.apk`).
Pobierz go na telefonie z Androidem 8.0 lub nowszym i otwórz — system poprosi o zgodę na instalację z nieznanego źródła.

## Budowanie lokalnie

Wymagania: Android SDK, JDK 17, Rust (wersję wybierze `rust-toolchain.toml`),
[`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk) 4.1.2. Właściwy NDK skrypt doinstaluje sam.

```sh
export ANDROID_HOME=/ścieżka/do/android-sdk
./scripts/build-apk.sh               # rdzeń, powiązania Kotlin i APK + SHA256SUMS
```

Testy rdzenia: `cargo test`. Testy na urządzeniu lub emulatorze: `./gradlew connectedDebugAndroidTest`.

## Powtarzalna kompilacja

APK zbudowany z tych samych źródeł jest **identyczny bajt w bajt** — niezależnie od komputera
i katalogu. Dzięki temu każdy może sprawdzić, że plik z zakładki Releases powstał z kodu w repozytorium:

1. Zrób fork repozytorium i w zakładce **Actions** uruchom **„Powtarzalna kompilacja”**.
2. Workflow zbuduje APK dwa razy (na różnych maszynach i w różnych katalogach), porówna je
   ze sobą i z sumami `SHA256SUMS` opublikowanymi w wersji testowej.

Albo lokalnie: `./scripts/build-apk.sh` i porównaj `android/app/build/outputs/apk/debug/SHA256SUMS`
z plikiem `SHA256SUMS` z wydania (`app-arm64-v8a-debug.apk` = `prometh-testowa.apk`).
Przypięte są: Rust, Android NDK, JDK, Gradle i wszystkie biblioteki (`Cargo.lock`, Gradle).

## Licencja

Prometh jest wolnym oprogramowaniem na licencji [GNU GPL v3](LICENSE).
