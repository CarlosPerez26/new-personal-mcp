#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "Uso: $0 <ruta_repo_objetivo> <tool> [args_json]" >&2
  exit 1
fi

REPO_PATH="$(cd "$1" && pwd)"
TOOL="$2"
if [ "$#" -ge 3 ]; then
  ARGS_JSON="$3"
else
  ARGS_JSON="{}"
fi

exec docker run --rm \
  --user "$(id -u):$(id -g)" \
  -v "${REPO_PATH}:/workspace/target" \
  new-personal-mcp:mvp \
  call "${TOOL}" "${ARGS_JSON}"
