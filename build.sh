#!/bin/sh
# Builds the release APK (arm64 + 32-bit ARM) and copies it next to this script.
# It is signed when src-tauri/gen/android/keystore.properties exists.
set -e
cd "$(dirname "$0")"
. ./env.sh
export RUSTC_WRAPPER="$PWD/rustc-wrapper.sh"
[ -d node_modules ] || npm install --no-audit --no-fund
npx tauri android build --apk --target aarch64 --target armv7
out=src-tauri/gen/android/app/build/outputs/apk/universal/release
apk="$out/app-universal-release.apk"
[ -f "$apk" ] || apk="$out/app-universal-release-unsigned.apk"
if unzip -p "$apk" | grep -aqF "$HOME/"; then
  echo "error: the APK contains paths from $HOME; run 'cargo clean' and build again" >&2
  exit 1
fi
cp "$apk" DeezPortal.apk
ls -l DeezPortal.apk
