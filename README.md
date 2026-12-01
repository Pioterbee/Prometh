# Prometh

Komunikator peer-to-peer bez serwera pośredniczącego. Wiadomości są szyfrowane end-to-end na telefonie nadawcy i odszyfrowywane dopiero na telefonie odbiorcy, a cała historia rozmów jest przechowywana wyłącznie na urządzeniu użytkownika.

> **Status:** wczesny etap rozwoju. Kod nie przeszedł jeszcze audytu bezpieczeństwa — nie używaj go do komunikacji, od której zależy czyjeś bezpieczeństwo.

## Założenia

- **Bez kont i numerów telefonu** — tożsamość to para kluczy wygenerowana na telefonie.
- **Bez serwera** — telefony łączą się bezpośrednio przez usługi cebulowe sieci Tor, a w pobliżu przez Bluetooth / Wi-Fi Direct.
- **Szyfrowanie end-to-end** — protokół Olm (Double Ratchet) z biblioteki [vodozemac](https://github.com/matrix-org/vodozemac).
- **Historia tylko na telefonie** — zaszyfrowana baza SQLCipher, klucz chroniony przez Android Keystore / iOS Keychain.
- **Łatwe dodawanie kontaktów** — kod QR przy spotkaniu albo jednorazowy link zaproszenia, weryfikacja numerem bezpieczeństwa.

## Struktura

| Katalog | Zawartość |
| --- | --- |
| `core/` | Rdzeń w Ruście: tożsamość, zaproszenia, szyfrowanie, format ramek, baza, kolejka wysyłki |
| `android/` | Aplikacja na Androida (Kotlin) — w przygotowaniu |

## Licencja

Prometh jest wolnym oprogramowaniem na licencji [GNU GPL v3](LICENSE).
