#!/usr/bin/env bash
# Gibt die Brisa-Version aus dem Workspace-Cargo.toml aus (z. B. 0.4.0).
set -euo pipefail
cd "$(dirname "$0")/.."
sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1
