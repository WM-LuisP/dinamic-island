#!/bin/bash
# Script de pruebas para isla-dinamica (rama budgie)
# Configura HOME a un directorio temporal con datos de prueba para tokens

set -e

TEST_HOME="/tmp/isla-test"
BIN="./target/debug/isla-dinamica"

echo "=== Entorno de pruebas isla-dinamica (budgie) ==="
echo "TEST_HOME: $TEST_HOME"
echo "Binario: $BIN"
echo ""

# Verificar que el binario existe
if [ ! -x "$BIN" ]; then
    echo "ERROR: El binario no existe. Ejecuta 'cargo build' primero."
    exit 1
fi

# Verificar dependencias del sistema
echo "--- Verificando dependencias del sistema ---"
for cmd in python3 loginctl xset; do
    if command -v "$cmd" >/dev/null 2>&1; then
        echo "  OK: $cmd"
    else
        echo "  FALTA: $cmd"
    fi
done

# Verificar Haar cascade de OpenCV
if [ -f /usr/share/opencv4/haarcascades/haarcascade_frontalface_default.xml ]; then
    echo "  OK: OpenCV Haar cascade"
else
    echo "  FALTA: OpenCV Haar cascade"
fi

echo ""
echo "--- Datos de prueba creados ---"
echo "Claude Code JSONL:"
ls -la "$TEST_HOME/.claude/projects/test-project/"
echo ""
echo "OpenCode DB:"
ls -la "$TEST_HOME/.local/share/opencode/"

echo ""
echo "=== Ejecutando la aplicación ==="
echo "HOME=$TEST_HOME dbus-run-session -- $BIN"
echo ""
echo "Para probar:"
echo "  1. Abre la isla (pasa el ratón por arriba-centro)"
echo "  2. Ve a 'Más' y activa 'Tokens'"
echo "  3. Ve a 'Inicio' y haz clic en 'Tokens'"
echo "  4. Ve a 'Más' y activa 'Presencia (cámara)'"
echo "  5. Ve a 'Inicio' y haz clic en 'Presencia'"
echo ""
echo "Presiona Ctrl+C para detener la aplicación"
echo ""

# Ejecutar con HOME apuntando al directorio de prueba
HOME="$TEST_HOME" dbus-run-session -- "$BIN"
