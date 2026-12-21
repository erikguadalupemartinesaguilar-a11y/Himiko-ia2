#!/usr/bin/env bash
# Arranca el núcleo Rust (API local) y la interfaz Next.js.
set -e
cd "$(dirname "$0")/.."
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
if command -v cargo >/dev/null 2>&1; then
  HIMIKO_DATA="${HIMIKO_DATA:-./data}" cargo run -q -p himiko-server &
  CORE_PID=$!
  trap 'kill $CORE_PID 2>/dev/null' EXIT
else
  echo "cargo no encontrado: la interfaz arrancará sin el núcleo Rust" >&2
fi
exec pnpm exec next dev
