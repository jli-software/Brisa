#!/usr/bin/env bash
# Builds Brisa from this repository and installs it for the current user on
# Linux – until releases with their own install.sh exist.
#
#   ./scripts/install-from-source.sh              build and install (again = update)
#   ./scripts/install-from-source.sh --uninstall  remove (data stays)
#
#   ~/.local/bin/brisa                            the binary
#   ~/.local/share/applications/brisa.desktop     launcher
#
# Data (articles, settings) lives in ~/.local/share/brisa and is never
# touched; the AI key lives in the Secret Service (gnome-keyring, KeePassXC).
set -euo pipefail
cd "$(dirname "$0")/.."

[[ "$(uname -s)" == "Linux" ]] || { echo "Linux only for now." >&2; exit 1; }

bin="$HOME/.local/bin/brisa"
desktop="${XDG_DATA_HOME:-$HOME/.local/share}/applications/brisa.desktop"

if [[ "${1:-}" == "--uninstall" ]]; then
    rm -f "$bin" "$desktop"
    echo "==> Brisa removed (data stays in ~/.local/share/brisa)"
    exit 0
fi

cargo build --release -p brisa --locked

echo "==> $bin"
mkdir -p "$(dirname "$bin")"
# New file next to it, then rename: a running Brisa keeps its old binary.
install -m 755 target/release/brisa "$bin.new"
mv -f "$bin.new" "$bin"

echo "==> $desktop"
mkdir -p "$(dirname "$desktop")"
cat > "$desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Brisa
GenericName=News Reader
Comment=News reader with German summaries
Exec=$bin
Icon=application-rss+xml
Terminal=false
Categories=Network;News;
StartupWMClass=brisa
DESKTOP
command -v update-desktop-database >/dev/null \
    && update-desktop-database "$(dirname "$desktop")" 2>/dev/null || true

case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) echo "Note: ~/.local/bin is not in PATH; start Brisa from the app menu." ;;
esac
echo "==> Brisa $("$bin" --version | cut -d' ' -f2) installed"
