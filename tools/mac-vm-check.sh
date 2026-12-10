#!/usr/bin/env bash
# Windows (Git Bash): compile check of the macOS and iOS apps in a local macOS VM run by
# WSM ("Windows Subsystem for macOS"), so a broken Apple build shows up before CI does.
# A compile check only: nothing is run or signed. Guide: docs/APPLE_BUILDS_ON_WINDOWS.md.
#
#   bash tools/mac-vm-check.sh [macos|ios|both]       build check (default: both)
#   bash tools/mac-vm-check.sh setup [--xcode <xip>]  prepare the VM (once; again after a Flutter upgrade)
#   or from PowerShell: powershell -ExecutionPolicy Bypass -File tools\mac-vm-check.ps1 [-Target ios]
#
# Sends the working tree (tracked + untracked, not ignored: uncommitted changes count) to
# ~/dev/phoenix-player in the VM, then runs `flutter build macos --release` (arm64 only,
# cross-compiled, as in CI) and/or
# `tools/build-ffmpeg-ios.sh` + `flutter build ios --release --no-codesign`, like release.yml.
# Build caches (app/build, third_party, target) stay in the VM. Logs: ~/dev/check-<target>.log.
# Needs macOS running in WSM with an app window open (an idle VM can freeze).
set -euo pipefail
target="${1:-both}"
case "$target" in macos|ios|both|setup) ;; *) echo "usage: $0 [macos|ios|both] | setup [--xcode <xip>]" >&2; exit 2 ;; esac
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WSM="${LOCALAPPDATA:-$HOME/AppData/Local}/Programs/WSM"
KEY="$(cygpath -u "$WSM" 2>/dev/null || echo "$WSM")/runtime/config/guest/id_ed25519"
mkdir -p "$HOME/.ssh"
g() { ssh -i "$KEY" -p 2222 -o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=30 \
  -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="$HOME/.ssh/wsm_known_hosts" wsm@127.0.0.1 "$@"; }

[ -f "$KEY" ] || { echo "No WSM SSH key at $KEY: install WSM and finish its macOS setup first." >&2; exit 1; }
g true 2>/dev/null || { echo "Can't reach the macOS VM on 127.0.0.1:2222: start macOS in WSM first." >&2; exit 1; }

if [ "$target" = setup ]; then
  if [ "${2:-}" = --xcode ]; then
    xip="${3:?--xcode needs the path to Xcode_26.x_Universal.xip}"
    [ -f "$xip" ] || { echo "No file at $xip" >&2; exit 2; }
    case "$(basename "$xip")" in
      *Apple_silicon*) echo "$xip is the Apple-silicon-only Xcode: the VM's CPU is Intel. Download the Universal .xip." >&2; exit 1 ;;
    esac
    echo "== copying $(basename "$xip") into the VM and unpacking it to /Applications (several minutes)"
    g 'mkdir -p ~/dev && cat > ~/dev/Xcode.xip' < "$xip"
    g 'cd ~/dev && rm -rf Xcode.app && xip --expand Xcode.xip >/dev/null && rm -rf /Applications/Xcode.app &&
       mv Xcode.app /Applications/Xcode.app && rm Xcode.xip && echo "Xcode is in /Applications"'
    echo "Now, in the VM's Terminal (sudo asks for the password in %LOCALAPPDATA%\\Programs\\WSM\\runtime\\config\\guest\\password):"
    echo "  sudo xcode-select -s /Applications/Xcode.app"
    echo "  sudo xcodebuild -license accept"
    echo "  sudo xcodebuild -runFirstLaunch"
    echo "then run: bash tools/mac-vm-check.sh setup"
    exit 0
  fi
  version="${FLUTTER_VERSION:-$(cd "$ROOT/app" && flutter --version --machine 2>/dev/null |
    sed -n 's/.*"frameworkVersion": *"\([^"]*\)".*/\1/p')}"
  [ -n "$version" ] || { echo "Can't read the Flutter version on Windows: set FLUTTER_VERSION." >&2; exit 1; }
  echo "== preparing the VM (Flutter $version, the same as on Windows)"
  g 'mkdir -p ~/dev && cat > ~/dev/mac-vm-setup.sh' < "$ROOT/tools/mac-vm-setup.sh"
  g "caffeinate -dims -t 7200 >/dev/null 2>&1 & bash ~/dev/mac-vm-setup.sh $version"
  exit $?
fi

echo "== sending the working tree"
cd "$ROOT"
git ls-files -co --exclude-standard -z | tar --null -T - -cf - |
  g 'rm -rf ~/dev/pp-src && mkdir -p ~/dev/pp-src ~/dev/phoenix-player && tar -xf - -C ~/dev/pp-src &&
     rsync -a --delete --exclude /app/build/ --exclude /third_party/ --exclude /target/ \
       --exclude .dart_tool/ --exclude /app/ios/Pods/ --exclude /app/macos/Pods/ \
       ~/dev/pp-src/ ~/dev/phoenix-player/ && rm -rf ~/dev/pp-src'

# The guest side: one target per run, under nohup so a dropped SSH session doesn't stop it.
g 'cat > ~/dev/check.sh' <<'GUEST'
export PATH="$HOME/.rubies/portable-ruby/3.4.5/bin:$HOME/.local/bin:$HOME/dev/flutter/bin:$HOME/.cargo/bin:$PATH"
export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8
t="$1"; log="$HOME/dev/check-$t.log"; repo="$HOME/dev/phoenix-player"
{
  date; cd "$repo/app" && flutter pub get >/dev/null || exit 1
  if [ "$t" = macos ]; then
    # Like release.yml: Apple Silicon only (cross-compiled; the VM's CPU is Intel).
    flutter config --enable-macos-arm64-only >/dev/null && flutter build macos --release &&
      lipo -archs "build/macos/Build/Products/Release/Phoenix Player.app/Contents/MacOS/Phoenix Player"
  else
    FLUTTER_XCODE_OBJROOT="$repo/app/build/ios-obj" bash "$repo/tools/build-ffmpeg-ios.sh" &&
      test -f "$repo/third_party/ffmpeg/ios/aarch64-apple-ios/libphoenix_fftools.a" &&
      FLUTTER_XCODE_OBJROOT="$repo/app/build/ios-obj" flutter build ios --release --no-codesign
  fi
} > "$log" 2>&1
echo "EXIT $?" >> "$log"; date >> "$log"
GUEST

run() {
  local t="$1"
  echo "== building $t in the VM (log: ~/dev/check-$t.log)"
  g "rm -f ~/dev/check-$t.log; caffeinate -dims -t 14400 >/dev/null 2>&1 & nohup sh ~/dev/check.sh $t >/dev/null 2>&1 &"
  local start=$SECONDS
  until g "grep -q '^EXIT' ~/dev/check-$t.log 2>/dev/null" 2>/dev/null; do sleep 20; done
  local code; code="$(g "sed -n 's/^EXIT //p' ~/dev/check-$t.log")"
  if [ "$code" = 0 ]; then
    echo "OK: $t builds ($(( (SECONDS - start) / 60 )) min)"; g "grep -E '^(✓|Built|arm64|x86_64)' ~/dev/check-$t.log" || true
  else
    echo "FAILED: $t (exit $code). Errors:"
    g "grep -n -i -E 'error[: ]|failed|exception' ~/dev/check-$t.log | grep -v -i 'warning' | head -40; echo '-- last lines:'; tail -25 ~/dev/check-$t.log"
    return 1
  fi
}

rc=0
if [ "$target" != ios ]; then run macos || rc=1; fi
if [ "$target" != macos ]; then run ios || rc=1; fi
exit $rc
