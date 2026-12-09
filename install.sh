#!/bin/sh
# Instala isla-dinamica en ~/.local: binario + launcher de menú (+ autostart
# si config.toml tiene autostart = true). Uso: ./install.sh [--uninstall]
set -e
cd "$(dirname "$0")"

APP=isla-dinamica
BIN="$HOME/.local/bin/$APP"
LAUNCHER="$HOME/.local/share/applications/$APP.desktop"
AUTOSTART="$HOME/.config/autostart/$APP.desktop"
CONFIG="$HOME/.config/isla-dinamica/config.toml"

if [ "$1" = "--uninstall" ]; then
  rm -f "$BIN" "$LAUNCHER" "$AUTOSTART"
  echo "desinstalado (config.toml y recetas se conservan)"
  exit 0
fi

cargo build --release
install -Dm755 "target/release/$APP" "$BIN"

install -d "$HOME/.local/share/applications"
cat > "$LAUNCHER" <<EOF
[Desktop Entry]
Type=Application
Name=Isla Dinámica
Comment=Píldora de actividad del sistema
Exec=$BIN
Terminal=false
Categories=Utility;
EOF

# Autostart solo si el usuario lo tiene activado en config (la app al arrancar
# lo re-sincroniza igualmente y lo borra si está en false).
if grep -q '^autostart = true' "$CONFIG" 2>/dev/null; then
  install -Dm644 "$LAUNCHER" "$AUTOSTART"
  echo "autostart: instalado"
else
  echo "autostart: desactivado (actívalo con autostart = true en $CONFIG o el botón ⚡)"
fi

command -v desktop-file-validate >/dev/null && desktop-file-validate "$LAUNCHER"
echo "instalado: $BIN (cierra y vuelve a abrir la isla para verlo)"
