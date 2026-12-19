# Prometh

Komunikator peer-to-peer bez serwera pośredniczącego. Wiadomości są szyfrowane end-to-end na telefonie nadawcy i odszyfrowywane dopiero na telefonie odbiorcy, a cała historia rozmów jest przechowywana wyłącznie na urządzeniu użytkownika.

> **Status:** wczesny etap rozwoju. Kod nie przeszedł jeszcze audytu bezpieczeństwa — nie używaj go do komunikacji, od której zależy czyjeś bezpieczeństwo.

## Założenia

- **Bez kont i numerów telefonu** — tożsamość to para kluczy wygenerowana na telefonie.
- **Bez serwera** — telefony łączą się bezpośrednio przez usługi cebulowe sieci Tor, a w pobliżu przez Bluetooth / Wi-Fi Direct.
- **Szyfrowanie end-to-end** — protokół Olm (Double Ratchet) z biblioteki [vodozemac](https://github.com/matrix-org/vodozemac).
- **Historia tylko na telefonie** — zaszyfrowana baza SQLCipher, klucz chroniony przez Android Keystore / iOS Keychain.
- **Łatwe dodawanie kontaktów** — kod QR przy spotkaniu albo jednorazowy link zaproszenia, weryfikacja numerem bezpieczeństwa.
- **Ochrona przed AI na telefonie** — powiadomienia domyślnie bez treści wiadomości, ochrona ekranu domyślnie włączona (zrzuty, nagrywanie, odczyt ekranu przez asystentów), klawiatura w trybie incognito, skopiowany tekst oznaczony jako poufny, lista aplikacji z dostępem do ekranu lub powiadomień.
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

## Wydania podpisane kluczem właściciela

Wersja testowa jest podpisana kluczem testowym z repozytorium (`android/app/debug.keystore`) —
każdy może nim podpisać APK, więc nie nadaje się do publikacji. Wydania (`v1.1.0` itd.) podpisuje
klucz wydań przechowywany wyłącznie w GitHub Secrets.

**Jednorazowo — klucz** (na własnym komputerze, z JDK 17+):

```bash
./scripts/nowy-klucz-wydan.sh          # Linux / macOS / Git Bash na Windows
```

Na Windows bez Git Bash (PowerShell):

```powershell
keytool -genkeypair -storetype PKCS12 -keystore prometh-wydania.jks -alias prometh `
  -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=Prometh, O=Pioterbee"
[Convert]::ToBase64String([IO.File]::ReadAllBytes("prometh-wydania.jks")) | Set-Content PROMETH_KEYSTORE_BASE64.txt
```

Potem w GitHub: **Settings → Secrets and variables → Actions → New repository secret** — cztery sekrety:
`PROMETH_KEYSTORE_BASE64` (zawartość pliku `.txt`), `PROMETH_KEYSTORE_PASSWORD`,
`PROMETH_KEY_ALIAS` (`prometh`), `PROMETH_KEY_PASSWORD` (to samo hasło).
**Kopia pliku `.jks` i hasła poza komputerem jest obowiązkowa** — bez nich nie da się wydać aktualizacji.

**Każde wydanie:** GitHub → **Actions → Wydanie → Run workflow**, w polu wersji wpisz np. `v1.1.0`
(musi się zgadzać z `versionName` w `android/app/build.gradle.kts`). Workflow zbuduje APK, sprawdzi
podpis, utworzy znacznik i opublikuje wydanie z sumami SHA-256 i odciskiem certyfikatu.
Można też wypchnąć znacznik: `git tag v1.1.0 && git push origin v1.1.0`.

Przejście z wersji testowej na wydanie wymaga odinstalowania aplikacji (inny klucz) —
najpierw kopia zapasowa w aplikacji, potem przywrócenie po instalacji.

## Licencja

Prometh jest wolnym oprogramowaniem na licencji [GNU GPL v3](LICENSE).
