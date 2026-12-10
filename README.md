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

Wymagania: Rust, [`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk), Android SDK z NDK, JDK 17.

```sh
export ANDROID_NDK_HOME=/ścieżka/do/ndk
./scripts/build-android-core.sh      # rdzeń na Androida + powiązania Kotlin
cd android && ./gradlew assembleDebug
```

Testy rdzenia: `cargo test`. Testy na urządzeniu lub emulatorze: `./gradlew connectedDebugAndroidTest`.

## Licencja

Prometh jest wolnym oprogramowaniem na licencji [GNU GPL v3](LICENSE).
