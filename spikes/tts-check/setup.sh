#!/usr/bin/env bash
# Prepares a work directory for measure.py: a Python virtual environment with both
# engines and the Polish voices. Everything goes under the one directory given as the
# argument, so that it can be removed in one step afterwards. Needs no root rights.
#
#   ./setup.sh WORK_DIR [--skip-models]
#
# Versions are pinned to what was current when this check was written; see README.md.
set -euo pipefail

WORK=${1:?usage: setup.sh WORK_DIR [--skip-models]}
SKIP_MODELS=${2:-}
PIPER_VERSION=1.9.0
SHERPA_VERSION=2.0.3
UV_VERSION=0.13.12
PYTHON_VERSION=3.12

mkdir -p "$WORK"/bin "$WORK"/models/piper "$WORK"/models/sherpa
WORK=$(cd "$WORK" && pwd)
export UV_CACHE_DIR="$WORK/uv-cache"
export UV_PYTHON_INSTALL_DIR="$WORK/python"

# uv: the one on PATH if there is one, otherwise the release binary in WORK/bin.
if command -v uv >/dev/null 2>&1; then
  UV=$(command -v uv)
else
  UV="$WORK/bin/uv"
  if [ ! -x "$UV" ]; then
    case "$(uname -s)-$(uname -m)" in
      Linux-x86_64) triple=x86_64-unknown-linux-gnu ;;
      Linux-aarch64) triple=aarch64-unknown-linux-gnu ;;
      Darwin-arm64) triple=aarch64-apple-darwin ;;
      *) echo "no uv binary known for $(uname -s)-$(uname -m)" >&2; exit 1 ;;
    esac
    curl -fsSL "https://github.com/astral-sh/uv/releases/download/$UV_VERSION/uv-$triple.tar.gz" \
      | tar -xz -C "$WORK/bin" --strip-components=1
  fi
fi

if [ ! -x "$WORK/venv/bin/python" ]; then
  "$UV" venv -q -p "$PYTHON_VERSION" "$WORK/venv"
fi
"$UV" pip install -q -p "$WORK/venv/bin/python" "piper-tts==$PIPER_VERSION" "sherpa-onnx==$SHERPA_VERSION"
"$WORK/venv/bin/python" -I -c 'import importlib.metadata as m
for p in ("piper-tts", "sherpa-onnx", "onnxruntime", "numpy"):
    try: print(p, m.version(p))
    except m.PackageNotFoundError: print(p, "not installed")'

[ "$SKIP_MODELS" = "--skip-models" ] && exit 0

# Piper voices: the Polish ones of huggingface.co/rhasspy/piper-voices.
HF=https://huggingface.co/rhasspy/piper-voices/resolve/main/pl/pl_PL
for v in darkman/medium gosia/medium mc_speech/medium mls_6892/low bass/high; do
  name="pl_PL-${v%/*}-${v#*/}"
  dir="$WORK/models/piper/$name"
  mkdir -p "$dir"
  for f in "$name.onnx" "$name.onnx.json" MODEL_CARD; do
    [ -s "$dir/$f" ] || curl -fsSL -o "$dir/$f" "$HF/$v/$f"
  done
done

# sherpa-onnx voices: the Polish ones of k2-fsa.github.io/sherpa/onnx/tts/all/Polish/.
GH=https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models
for m in vits-piper-pl_PL-bass-high vits-piper-pl_PL-darkman-medium vits-piper-pl_PL-gosia-medium \
  vits-piper-pl_PL-jarvis_wg_glos-medium vits-piper-pl_PL-justyna_wg_glos-medium \
  vits-piper-pl_PL-mc_speech-medium vits-piper-pl_PL-meski_wg_glos-medium \
  vits-piper-pl_PL-zenski_wg_glos-medium sherpa-onnx-supertonic-3-tts-int8-2026-05-11; do
  [ -d "$WORK/models/sherpa/$m" ] || curl -fsSL "$GH/$m.tar.bz2" | tar -xj -C "$WORK/models/sherpa"
done
du -sh "$WORK"/models/piper/* "$WORK"/models/sherpa/*
