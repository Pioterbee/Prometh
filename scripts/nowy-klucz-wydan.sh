#!/usr/bin/env bash
# Tworzy klucz wydań Prometh NA TWOIM KOMPUTERZE i przygotowuje wartości
# sekretów do wklejenia w GitHub (Settings → Secrets and variables → Actions).
#
# Wymaga: keytool (jest w każdym JDK 17+), base64.
# Klucz nie opuszcza komputera inaczej niż przez to, co sam wkleisz do GitHuba.
set -euo pipefail

OUT="${1:-$HOME/prometh-klucz-wydan}"
ALIAS=prometh
mkdir -p "$OUT"
chmod 700 "$OUT"
KS="$OUT/prometh-wydania.jks"
if [ -e "$KS" ]; then
  echo "Plik $KS już istnieje — nie nadpisuję istniejącego klucza." >&2
  exit 1
fi

read -r -s -p "Hasło do klucza (min. 16 znaków): " PW; echo
read -r -s -p "Powtórz hasło: " PW2; echo
[ "$PW" = "$PW2" ] || { echo "Hasła się różnią." >&2; exit 1; }
[ "${#PW}" -ge 16 ] || { echo "Hasło za krótkie." >&2; exit 1; }

# PKCS12: jedno hasło dla magazynu i klucza. 4096 bitów, ważność ~100 lat
# (klucza aplikacji Android nie da się zmienić bez utraty aktualizacji).
keytool -genkeypair -storetype PKCS12 -keystore "$KS" -alias "$ALIAS" \
  -keyalg RSA -keysize 4096 -validity 36500 \
  -storepass "$PW" -dname "CN=Prometh, O=Pioterbee"

base64 < "$KS" | tr -d '\n' > "$OUT/PROMETH_KEYSTORE_BASE64.txt"
chmod 600 "$KS" "$OUT/PROMETH_KEYSTORE_BASE64.txt"

echo
echo "Gotowe. Odcisk certyfikatu (publiczny, do sprawdzania wydań):"
keytool -list -keystore "$KS" -storepass "$PW" -alias "$ALIAS" | grep -i "SHA-256" || true
cat <<INFO

Dodaj w GitHub → Pioterbee/Prometh → Settings → Secrets and variables → Actions:
  PROMETH_KEYSTORE_BASE64   = zawartość pliku $OUT/PROMETH_KEYSTORE_BASE64.txt
  PROMETH_KEYSTORE_PASSWORD = Twoje hasło
  PROMETH_KEY_ALIAS         = $ALIAS
  PROMETH_KEY_PASSWORD      = to samo hasło

WAŻNE: zrób kopię $KS i zapisz hasło w menedżerze haseł — najlepiej w dwóch
miejscach poza tym komputerem. Bez tego klucza nie wydasz już aktualizacji
(telefony odrzucą APK podpisany innym kluczem). GitHub nie pozwala odczytać
sekretu z powrotem. Po dodaniu sekretów usuń PROMETH_KEYSTORE_BASE64.txt.
INFO
