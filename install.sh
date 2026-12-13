#!/bin/bash
# install.sh - Instala isla-dinamica en Linux.
#
# Uso:
#   ./install.sh              # compila e instala binario, launcher y autostart
#   ./install.sh --uninstall  # elimina binario, launcher y autostart
#   ./install.sh --deps       # solo intenta instalar dependencias del sistema
#   ./install.sh --doctor     # diagnostica el entorno (backend, herramientas)
#
# Las rutas de instalación están bajo $HOME (no se requiere root salvo para
# instalar paquetes del sistema con --deps, donde se usa sudo -A).
set -euo pipefail

cd "$(dirname "$0")"

APP=isla-dinamica
BIN_DIR="$HOME/.local/bin"
BIN="$BIN_DIR/$APP"
LAUNCHER="$HOME/.local/share/applications/$APP.desktop"
AUTOSTART="$HOME/.config/autostart/$APP.desktop"
CONFIG_DIR="$HOME/.config/$APP"
CONFIG="$CONFIG_DIR/config.toml"
DATA_DIR="$HOME/.local/share/$APP"
STATE_DIR="$HOME/.local/state/$APP"
LOG_DIR="$STATE_DIR/logs"

# ---------- utilidades ----------
ok()   { printf '\033[32m[ok]\033[0m %s\n' "$*"; }
info() { printf '\033[34m..\033[0m %s\n' "$*"; }
warn() { printf '\033[33m[!]\033[0m %s\n' "$*" >&2; }
err()  { printf '\033[31m[error]\033[0m %s\n' "$*" >&2; }

have() { command -v "$1" >/dev/null 2>&1; }

# ---------- detección de gestor de paquetes ----------
detect_pkgmgr() {
    if   have apt-get;   then echo apt
    elif have dnf;       then echo dnf
    elif have pacman;    then echo pacman
    elif have zypper;    then echo zypper
    elif have apk;       then echo apk
    else echo ""
    fi
}

# Paquetes por gestor. gh, nmcli, bluetoothctl, wpctl, pkexec son opcionales.
pkg_map() {
    case "$1" in
        apt)   echo "cargo libgtk-4-dev libgtk4-layer-shell-dev git libopencv-dev pkg-config libssl-dev" ;;
        dnf)   echo "cargo gtk4-devel gtk-layer-shell-devel git opencv-devel pkgconf openssl-devel" ;;
        pacman)echo "cargo gtk4 gtk-layer-shell git opencv pkgconf openssl" ;;
        zypper)echo "cargo gtk4-devel gtk-layer-shell-devel git opencv-devel pkgconf libopenssl-devel" ;;
        apk)   echo "cargo gtk4-dev gtk-layer-shell-dev git opencv-dev pkgconf openssl-dev build-base" ;;
        *)     echo "" ;;
    esac
}

install_deps() {
    local pm; pm="$(detect_pkgmgr)"
    if [ -z "$pm" ]; then
        err "No se detectó un gestor de paquetes soportado (apt/dnf/pacman/zypper/apk)."
        return 1
    fi
    local pkgs; pkgs="$(pkg_map "$pm")"
    info "Gestor de paquetes detectado: $pm"
    info "Paquetes a instalar: $pkgs"

    case "$pm" in
        apt)   sudo -A apt-get update && sudo -A apt-get install -y $pkgs ;;
        dnf)   sudo -A dnf install -y $pkgs ;;
        pacman)sudo -A pacman -Sy --needed --noconfirm $pkgs ;;
        zypper)sudo -A zypper install -y $pkgs ;;
        apk)   sudo -A apk add $pkgs ;;
    esac
    ok "Dependencias del sistema instaladas"
}

# ---------- diagnóstico ----------
doctor() {
    echo "=== Diagnóstico isla-dinamica ==="
    echo
    echo "-- Entorno --"
    echo "SO:        $(uname -srm)"
    echo "Shell:     $SHELL"
    echo "HOME:      $HOME"
    echo "XDG_SESSION_TYPE: ${XDG_SESSION_TYPE:-<no definido>}"
    echo "XDG_CURRENT_DESKTOP: ${XDG_CURRENT_DESKTOP:-<no definido>}"
    echo
    echo "-- Herramientas de compilación --"
    for t in cargo rustc pkg-config make gcc cc; do
        if have "$t"; then ok "$t: $(command -v "$t")"; else warn "$t: no encontrado"; fi
    done
    echo
    echo "-- Dependencias del sistema --"
    for t in git gh nmcli bluetoothctl wpctl pkexec grim slurp spectacle maim scrot wf-recorder ffmpeg desktop-file-validate; do
        if have "$t"; then ok "$t: $(command -v "$t")"; else info "$t: no encontrado (opcional)"; fi
    done
    echo
    echo "-- OpenCV (Presencia) --"
    if [ -f /usr/share/opencv4/haarcascades/haarcascade_frontalface_default.xml ]; then
        ok "Haar cascade: /usr/share/opencv4/haarcascades/haarcascade_frontalface_default.xml"
    else
        warn "Haar cascade: no encontrado (Presencia no funcionará)"
    fi
    echo
    echo "-- Instalación actual --"
    for p in "$BIN" "$LAUNCHER" "$AUTOSTART" "$CONFIG"; do
        if [ -e "$p" ]; then ok "$p: presente"; else info "$p: ausente"; fi
    done
    echo
    echo "Recomendación: en GNOME Wayland usa GDK_BACKEND=x11 para centrar la isla."
}

# ---------- compilar ----------
build() {
    if ! have cargo; then
        err "cargo no está instalado. Ejecuta ./install.sh --deps o instala Rust."
        return 1
    fi
    info "Compilando $APP en modo release..."
    cargo build --release
    ok "Compilación completa"
}

# ---------- crear directorios ----------
create_dirs() {
    install -d "$BIN_DIR"
    install -d "$HOME/.local/share/applications"
    install -d "$CONFIG_DIR"
    install -d "$DATA_DIR"
    install -d "$LOG_DIR"
    ok "Directorios creados"
}

# ---------- instalar binario ----------
install_bin() {
    if [ ! -f "target/release/$APP" ]; then
        err "No se encontró target/release/$APP. Ejecuta primero la compilación."
        return 1
    fi
    install -Dm755 "target/release/$APP" "$BIN"
    ok "Binario instalado en $BIN"
}

# ---------- launcher de menú ----------
install_launcher() {
    cat > "$LAUNCHER" <<EOF
[Desktop Entry]
Type=Application
Name=Isla Dinámica
Comment=Píldora de actividad del sistema
Exec=$BIN
Terminal=false
Categories=Utility;
EOF
    ok "Launcher instalado en $LAUNCHER"
    if have desktop-file-validate; then
        desktop-file-validate "$LAUNCHER" >/dev/null && ok "desktop-file-validate: OK" || warn "desktop-file-validate advirtió sobre el launcher"
    fi
}

# ---------- autostart ----------
install_autostart() {
    local enable=0
    if [ -f "$CONFIG" ] && grep -q '^autostart = true' "$CONFIG"; then
        enable=1
    fi
    if [ "$enable" = 1 ]; then
        install -Dm644 "$LAUNCHER" "$AUTOSTART"
        ok "Autostart activado en $AUTOSTART"
    else
        if [ -f "$AUTOSTART" ]; then rm -f "$AUTOSTART"; fi
        info "Autostart desactivado (actívalo con autostart = true en $CONFIG o el botón ⚡)"
    fi
}

# ---------- configuración inicial ----------
init_config() {
    if [ ! -f "$CONFIG" ]; then
        cat > "$CONFIG" <<EOF
# Configuración de isla-dinamica
repos = []
repo_roots = []
scan_depth = 1
modules_active = ["ports"]
ignorar = ["code", "claude", "opencode-cli"]
autostart = false
monitor = 0
hour24 = true
EOF
        ok "Configuración creada en $CONFIG"
    else
        info "Configuración ya existente en $CONFIG (se conserva)"
    fi
}

# ---------- instalar ----------
do_install() {
    create_dirs
    build
    install_bin
    install_launcher
    init_config
    install_autostart
    echo
    ok "Instalación completa: $BIN"
    info "Ejecuta: $BIN"
    info "En GNOME Wayland, prueba con: GDK_BACKEND=x11 $BIN"
}

# ---------- desinstalar ----------
do_uninstall() {
    rm -f "$BIN" "$LAUNCHER" "$AUTOSTART"
    ok "Desinstalado: $BIN, $LAUNCHER, $AUTOSTART"
    info "config.toml, recetas y logs se conservan en $HOME"
}

# ---------- main ----------
case "${1:-}" in
    --uninstall) do_uninstall ;;
    --deps)      install_deps ;;
    --doctor)    doctor ;;
    ""|install)  do_install ;;
    *)
        echo "Uso: $0 [--uninstall|--deps|--doctor]"
        exit 1
        ;;
esac
