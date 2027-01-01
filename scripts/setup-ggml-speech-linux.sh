#!/usr/bin/env bash
# ggml 音声エンジン（whisper.cpp + NeMo-Speech.cpp / Nemotron-3-Diarization）を開発環境へ準備する。
#
#   bash scripts/setup-ggml-speech-linux.sh [--backend vulkan|cpu] [--engines-dir DIR] [--skip-build] [--skip-models] [--skip-nemo] [--finalize-only]
#
# - 固定 commit からソースビルドし、既定では python_sidecar/speech-engines/<engine>/ へ配置する
#   （--engines-dir でリリースビルド用の src-tauri/resources/speech-engines などへ変更できる）
# - --skip-nemo: NeMo-Speech.cpp のビルドと Nemotron モデル取得を省く（Editor 版は whisper.cpp のみ）
# - --finalize-only: 配置済みエンジンの RUNPATH・libgomp・ライセンスを補修する（ビルド・モデル取得なし）
# - モデルは固定 revision から取得し、SHA-256 を検証して python_sidecar/models/ へ配置する
# - ネットワークを使うのはこのセットアップ時だけ。アプリの実行時は通信しない
# - システムに無いビルド依存（SPIRV-Headers / sentencepiece）はビルドキャッシュ内の prefix へ入れる（sudo 不要）
set -euo pipefail

BACKEND="vulkan"
SKIP_BUILD=0
SKIP_MODELS=0
SKIP_NEMO=0
FINALIZE_ONLY=0
ENGINES_DIR_ARG=""
while [ $# -gt 0 ]; do
  case "$1" in
    --backend) BACKEND="${2:-}"; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --skip-models) SKIP_MODELS=1; shift ;;
    --skip-nemo) SKIP_NEMO=1; shift ;;
    --finalize-only) FINALIZE_ONLY=1; SKIP_BUILD=1; SKIP_MODELS=1; shift ;;
    --engines-dir) ENGINES_DIR_ARG="${2:-}"; [ -n "$ENGINES_DIR_ARG" ] || { echo "--engines-dir にはディレクトリを指定してください" >&2; exit 2; }; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done
case "$BACKEND" in
  vulkan|cpu) ;;
  *) echo "--backend は vulkan / cpu を指定してください（cuda は未対応）: $BACKEND" >&2; exit 2 ;;
esac

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ENGINES_DIR="${ENGINES_DIR_ARG:-$REPO_ROOT/python_sidecar/speech-engines}"
case "$ENGINES_DIR" in /*) ;; *) ENGINES_DIR="$PWD/$ENGINES_DIR" ;; esac
MODELS_DIR="$REPO_ROOT/python_sidecar/models"
WORK="${XDG_CACHE_HOME:-$HOME/.cache}/lott-ggml-speech-build"
PREFIX="$WORK/prefix"
LOGS="$WORK/logs"
JOBS="${JOBS:-$(nproc)}"

# ---- 固定バージョン ----------------------------------------------------------
WHISPER_CPP_REPO="https://github.com/ggml-org/whisper.cpp.git"
WHISPER_CPP_COMMIT="d09f61a708f3487afa956ff578e60eae5e7a233c"
NEMO_SPEECH_REPO="https://github.com/NVIDIA/NeMo-Speech.cpp.git"
NEMO_SPEECH_COMMIT="97a15afa5caa9bce5baaa86c1184103877af4101"
SPIRV_HEADERS_REPO="https://github.com/KhronosGroup/SPIRV-Headers.git"
SPIRV_HEADERS_COMMIT="f1fa5178eced755a189619b8e4546bcc2ce69fdd"
SENTENCEPIECE_REPO="https://github.com/google/sentencepiece.git"
SENTENCEPIECE_COMMIT="31646a467d2051eb904e0b45de3a73e91fe1c1e3" # v0.2.1

# 形式: 配置先相対パス|URL|SHA-256
MODELS=(
  "cohere-transcribe-2.0/cohere-transcribe-2.0-Q8_0.gguf|https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q8_0.gguf|5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca"
  "whisper-ggml/ggml-large-v3-turbo.bin|https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo.bin|1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69"
  "whisper-ggml/ggml-silero-v6.2.0.bin|https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin|2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987"
  "nemotron-3-diarization/Nemotron-3-Diarization.q8_0.gguf|https://huggingface.co/nvidia/Nemotron-3-Diarization/resolve/f667ed73aee57d40cc39428eb768b4fd87a0a29e/Nemotron-3-Diarization.q8_0.gguf|08456d9e22cd9a323c0364d98375f3746d6e68507ebb705cd46438c534c7a3a1"
)

log() { printf '[ggml-speech] %s\n' "$*"; }
need() { command -v "$1" >/dev/null 2>&1 || { echo "必要なコマンドがありません: $1" >&2; exit 1; }; }

checkout() { # name repo commit [--recurse]
  local name="$1" repo="$2" commit="$3" dir="$WORK/src/$1"
  if [ ! -d "$dir/.git" ]; then
    log "取得: $name"
    git clone --quiet "$repo" "$dir"
  fi
  if [ "$(git -C "$dir" rev-parse HEAD)" != "$commit" ]; then
    git -C "$dir" fetch --quiet origin "$commit" || git -C "$dir" fetch --quiet origin
    git -C "$dir" checkout --quiet --detach "$commit"
  fi
  if [ "${4:-}" = "--recurse" ]; then
    git -C "$dir" submodule update --init --quiet ggml
  fi
}

build_deps() {
  if [ "$BACKEND" = "vulkan" ] && [ ! -f /usr/include/spirv/unified1/spirv.hpp ] && [ ! -f "$PREFIX/include/spirv/unified1/spirv.hpp" ]; then
    checkout SPIRV-Headers "$SPIRV_HEADERS_REPO" "$SPIRV_HEADERS_COMMIT"
    log "ビルド: SPIRV-Headers（ローカル prefix）"
    cmake -S "$WORK/src/SPIRV-Headers" -B "$WORK/build/SPIRV-Headers" -G Ninja \
      -DCMAKE_INSTALL_PREFIX="$PREFIX" -DSPIRV_HEADERS_ENABLE_TESTS=OFF >"$LOGS/spirv.log" 2>&1
    cmake --install "$WORK/build/SPIRV-Headers" >>"$LOGS/spirv.log" 2>&1
  fi
  if ! pkg-config --exists sentencepiece 2>/dev/null && [ ! -f "$PREFIX/include/sentencepiece_processor.h" ]; then
    checkout sentencepiece "$SENTENCEPIECE_REPO" "$SENTENCEPIECE_COMMIT"
    log "ビルド: sentencepiece（ローカル prefix、静的）"
    cmake -S "$WORK/src/sentencepiece" -B "$WORK/build/sentencepiece" -G Ninja \
      -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$PREFIX" -DSPM_ENABLE_SHARED=OFF >"$LOGS/sp.log" 2>&1
    cmake --build "$WORK/build/sentencepiece" -j "$JOBS" >>"$LOGS/sp.log" 2>&1
    cmake --install "$WORK/build/sentencepiece" >>"$LOGS/sp.log" 2>&1
  fi
}

# 実行ファイルと同じディレクトリのライブラリを RUNPATH=$ORIGIN で読ませ、OpenMP ランタイム（libgomp）を隣へ置く。
# システムの libvulkan.so.1 は同梱しない（GPU ドライバーの ICD はホストのローダーが解決する）。
# Windows 版が VC++ ランタイム（OpenMP 含む）を exe の隣へ置くのと同じ考え方で、libgomp が無い最小構成のホストでも動かす。
bundle_gomp_license() { # bin_dir
  local bin="$1" exception="" gpl="" f
  if [ -r /usr/share/doc/libgomp1/copyright ]; then
    # Debian の copyright は GPLv3 本文を common-licenses へ参照するだけなので、本文も添える。
    if [ ! -r /usr/share/common-licenses/GPL-3 ]; then
      echo "libgomp の GPLv3 本文（/usr/share/common-licenses/GPL-3）が見つかりません" >&2
      exit 1
    fi
    cat /usr/share/doc/libgomp1/copyright /usr/share/common-licenses/GPL-3 >"$bin/LICENSE-libgomp.txt"
  else
    # Arch / CachyOS（gcc-libs から libgomp へ分割された構成も含む）。
    for f in /usr/share/licenses/{libgomp,gcc-libs,gcc}/RUNTIME.LIBRARY.EXCEPTION; do
      if [ -r "$f" ]; then exception="$f"; break; fi
    done
    for f in /usr/share/licenses/spdx/GPL-3.0-or-later.txt /usr/share/licenses/common/GPL3/license.txt; do
      if [ -r "$f" ]; then gpl="$f"; break; fi
    done
    if [ -z "$exception" ] || [ -z "$gpl" ]; then
      echo "libgomp の GPLv3 本文・GCC Runtime Library Exception が見つかりません（Arch: licenses / libgomp または gcc-libs を確認）" >&2
      exit 1
    fi
    cat "$gpl" "$exception" >"$bin/LICENSE-libgomp.txt"
  fi
}

finalize_engine_bin() { # bin_dir
  local bin="$1" f gomp deps missing
  local elf_files=()
  for f in "$bin"/*; do
    [ -f "$f" ] && [ ! -L "$f" ] || continue
    [ "$(head -c 4 "$f")" = $'\177ELF' ] || continue
    elf_files+=("$f")
  done
  if [ "${#elf_files[@]}" -eq 0 ]; then
    echo "ELF ファイルがありません: $bin" >&2
    exit 1
  fi
  deps="$(LD_LIBRARY_PATH="$bin" ldd "${elf_files[@]}" 2>/dev/null || true)"
  if grep -q 'libgomp[.]so' <<<"$deps"; then
    gomp="$(awk '/libgomp[.]so[.]1 =>/ && $3 ~ /^\// { if (!path) path=$3 } END { print path }' <<<"$deps")"
    if [ -z "$gomp" ] || [ ! -r "$gomp" ]; then
      echo "libgomp.so.1 が見つかりません: $bin" >&2
      exit 1
    fi
    bundle_gomp_license "$bin"
    if [ ! -e "$bin/libgomp.so.1" ]; then
      cp -L "$gomp" "$bin/libgomp.so.1"
      elf_files+=("$bin/libgomp.so.1")
      log "libgomp を同梱: libgomp.so.1"
    fi
  fi
  # ライセンスなどのテキストは除外し、ELF の失敗は必ず検出する。
  for f in "${elf_files[@]}"; do
    if ! patchelf --set-rpath '$ORIGIN' "$f"; then
      echo "RUNPATH の設定に失敗しました: $f" >&2
      exit 1
    fi
    if [ "$(patchelf --print-rpath "$f")" != '$ORIGIN' ]; then
      echo "RUNPATH の検証に失敗しました: $f" >&2
      exit 1
    fi
  done
  # 隣のライブラリで解決できない依存を検査する（libvulkan.so.1 だけはホスト側で解決する前提）
  deps="$(env -u LD_LIBRARY_PATH ldd "${elf_files[@]}" 2>/dev/null || true)"
  if [ -z "$deps" ]; then
    echo "共有ライブラリの検査に失敗しました: $bin" >&2
    exit 1
  fi
  missing="$(awk '/not found/ && !/libvulkan[.]so[.]1/ { print $1 }' <<<"$deps" | sort -u | paste -sd' ' -)"
  if [ -n "$missing" ]; then
    echo "解決できない共有ライブラリがあります: $missing" >&2
    exit 1
  fi
  if [ "$BACKEND" = "vulkan" ] && ! grep -q 'libvulkan[.]so[.]1' <<<"$deps"; then
    echo "警告: Vulkan ビルドなのに libvulkan.so.1 へ依存していません: $bin" >&2
  fi
}

finalize_existing_engine() { # engine executable
  local dest="$ENGINES_DIR/$1"
  if [ ! -f "$dest/bin/$2" ]; then
    echo "補修対象のエンジンがありません: $dest/bin/$2" >&2
    exit 1
  fi
  # 補修失敗時にも既存エンジンを残す。
  rm -rf "$dest.tmp"
  cp -a "$dest" "$dest.tmp"
  finalize_engine_bin "$dest.tmp/bin"
  rm -rf "$dest"
  mv "$dest.tmp" "$dest"
  log "補修完了: $1（RUNPATH・libgomp・ライセンス検査済み）"
}

build_whisper() {
  checkout whisper.cpp "$WHISPER_CPP_REPO" "$WHISPER_CPP_COMMIT"
  local build="$WORK/build/whisper-$BACKEND" gpu=OFF
  [ "$BACKEND" = "vulkan" ] && gpu=ON
  log "ビルド: whisper.cpp（$BACKEND、静的リンク）"
  cmake -S "$WORK/src/whisper.cpp" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DBUILD_SHARED_LIBS=OFF -DGGML_VULKAN="$gpu" -DGGML_NATIVE=OFF \
    -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF >"$LOGS/whisper.log" 2>&1
  cmake --build "$build" -j "$JOBS" --target whisper-cli >>"$LOGS/whisper.log" 2>&1
  local dest="$ENGINES_DIR/whisper"
  rm -rf "$dest.tmp" && mkdir -p "$dest.tmp/bin"
  cp "$build/bin/whisper-cli" "$dest.tmp/bin/"
  finalize_engine_bin "$dest.tmp/bin"
  cp "$WORK/src/whisper.cpp/LICENSE" "$dest.tmp/LICENSE-whisper.cpp.txt"
  printf 'whisper.cpp %s\nbackend %s\n' "$WHISPER_CPP_COMMIT" "$BACKEND" >"$dest.tmp/BUILD_INFO.txt"
  rm -rf "$dest" && mv "$dest.tmp" "$dest"
}

build_cohere() {
  local commit=fcdf11ce393741db1bf7a84c9d3b6d74c6684866
  local src="$WORK/src/transcribe.cpp" build="$WORK/build/cohere-$BACKEND"
  local dest="$ENGINES_DIR/cohere" gpu=OFF
  checkout transcribe.cpp https://github.com/handy-computer/transcribe.cpp.git "$commit"
  git -C "$src" submodule update --init --recursive --quiet
  [ "$BACKEND" = "vulkan" ] && gpu=ON
  log "ビルド: transcribe.cpp（$BACKEND）"
  cmake -S "$REPO_ROOT/scripts/cohere-runner" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DLOTT_TRANSCRIBE_SOURCE="$src" -DTRANSCRIBE_VULKAN="$gpu" -DGGML_NATIVE=OFF >"$LOGS/cohere.log" 2>&1
  cmake --build "$build" -j "$JOBS" --target lott-cohere >>"$LOGS/cohere.log" 2>&1
  mkdir -p "$dest.tmp/bin"
  cp "$build/bin/lott-cohere" "$dest.tmp/bin/"
  cp "$src/LICENSE" "$dest.tmp/LICENSE-transcribe.cpp.txt"
  printf 'transcribe.cpp %s\nbackend %s\n' "$commit" "$BACKEND" >"$dest.tmp/BUILD_INFO.txt"
  finalize_engine_bin "$dest.tmp/bin"
  rm -rf "$dest" && mv "$dest.tmp" "$dest"
}

build_nemo() {
  checkout NeMo-Speech.cpp "$NEMO_SPEECH_REPO" "$NEMO_SPEECH_COMMIT" --recurse
  local preset="$BACKEND-diar"
  log "ビルド: NeMo-Speech.cpp（$preset）"
  (
    cd "$WORK/src/NeMo-Speech.cpp"
    rm -rf "build/$preset"
    scripts/configure.sh "$preset" -DGGML_NATIVE=OFF >"$LOGS/nemo.log" 2>&1
    cmake --build --preset "$preset" -j "$JOBS" >>"$LOGS/nemo.log" 2>&1
  )
  local out="$WORK/src/NeMo-Speech.cpp/build/$preset/bin" dest="$ENGINES_DIR/nemo"
  rm -rf "$dest.tmp" && mkdir -p "$dest.tmp/bin"
  # nemo-speech は RUNPATH=$ORIGIN なので、同じディレクトリの共有ライブラリと一緒に置く
  cp "$out/nemo-speech" "$dest.tmp/bin/"
  cp -P "$out"/*.so* "$dest.tmp/bin/" 2>/dev/null || true
  finalize_engine_bin "$dest.tmp/bin"
  for f in LICENSE NOTICE THIRD_PARTY_NOTICES.md; do
    cp "$WORK/src/NeMo-Speech.cpp/$f" "$dest.tmp/$f-NeMo-Speech.cpp" 2>/dev/null || true
  done
  printf 'NeMo-Speech.cpp %s\npreset %s\n' "$NEMO_SPEECH_COMMIT" "$preset" >"$dest.tmp/BUILD_INFO.txt"
  rm -rf "$dest" && mv "$dest.tmp" "$dest"
}

download_models() {
  for entry in "${MODELS[@]}"; do
    IFS='|' read -r rel url sha <<<"$entry"
    if [ "$SKIP_NEMO" -eq 1 ] && [[ "$rel" == nemotron-* || "$rel" == cohere-* ]]; then continue; fi
    local path="$MODELS_DIR/$rel"
    if [ -f "$path" ] && echo "$sha  $path" | sha256sum -c --status; then
      log "取得済み: $rel"
      continue
    fi
    log "取得: $rel"
    mkdir -p "$(dirname "$path")"
    local partial="$path.$sha.partial" status=0
    local curl_args=(-q --proto =https --proto-redir =https -fL --retry 3)
    curl "${curl_args[@]}" -C - -o "$partial" "$url" || status=$?
    if [[ "$status" == 33 ]]; then
      rm -f "$partial"
      curl "${curl_args[@]}" -o "$partial" "$url"
    elif [[ "$status" != 0 ]]; then
      return "$status"
    fi
    if ! echo "$sha  $partial" | sha256sum -c --status; then
      echo "SHA-256 が一致しません: $rel" >&2
      rm -f "$partial"
      exit 1
    fi
    mv "$partial" "$path"
  done
}

if [ "$SKIP_BUILD" -eq 0 ] || [ "$FINALIZE_ONLY" -eq 1 ]; then
  if ! command -v patchelf >/dev/null 2>&1; then
    echo "patchelf が必要です。Ubuntu: sudo apt-get install patchelf / Arch・CachyOS: sudo pacman -S --needed patchelf。導入後に再実行してください。" >&2
    exit 1
  fi
  need ldd
fi
if [ "$FINALIZE_ONLY" -eq 1 ]; then
  finalize_existing_engine whisper whisper-cli
  [ "$SKIP_NEMO" -eq 1 ] || finalize_existing_engine nemo nemo-speech
  [ "$SKIP_NEMO" -eq 1 ] || finalize_existing_engine cohere lott-cohere
  log "補修完了（ビルド・モデル取得なし）"
  exit 0
fi
need git; need curl; need sha256sum
mkdir -p "$WORK/src" "$WORK/build" "$LOGS" "$ENGINES_DIR"
if [ "$SKIP_BUILD" -eq 0 ]; then
  need cmake; need ninja; need c++
  [ "$BACKEND" = "vulkan" ] && need glslc
  export CMAKE_PREFIX_PATH="$PREFIX${CMAKE_PREFIX_PATH:+:$CMAKE_PREFIX_PATH}"
  export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
  # ggml-vulkan は spirv/unified1/spirv.hpp を include パスから直接読む
  export CPLUS_INCLUDE_PATH="$PREFIX/include${CPLUS_INCLUDE_PATH:+:$CPLUS_INCLUDE_PATH}"
  build_deps
  build_whisper
  [ "$SKIP_NEMO" -eq 1 ] || build_nemo
  [ "$SKIP_NEMO" -eq 1 ] || build_cohere
fi
[ "$SKIP_MODELS" -eq 0 ] && download_models

log "完了"
log "  whisper-cli : $ENGINES_DIR/whisper/bin/whisper-cli"
if [ "$SKIP_NEMO" -eq 0 ]; then
  log "  nemo-speech : $ENGINES_DIR/nemo/bin/nemo-speech"
  log "  models      : $MODELS_DIR/whisper-ggml/, $MODELS_DIR/nemotron-3-diarization/"
else
  log "  models      : $MODELS_DIR/whisper-ggml/"
fi
log "ビルドログ: $LOGS"
