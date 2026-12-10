#!/usr/bin/env bash
# Runs INSIDE the macOS VM (sent there by `tools/mac-vm-check.sh setup`): installs what the
# macOS and iOS compile check needs, for the VM's own user, without sudo or Homebrew. Each
# part is skipped when it's already there, so it's safe to run again (e.g. after a Flutter
# upgrade on Windows). See docs/APPLE_BUILDS_ON_WINDOWS.md.
#
#   bash mac-vm-setup.sh <flutter-version>      (the version Windows uses, e.g. 3.50.1)
#
# Installs: rustup (stable, Apple targets), Flutter <version> (~/dev/flutter), Homebrew's
# relocatable "portable Ruby" + CocoaPods (~/.rubies), GNU m4/autoconf/automake/libtool and
# pkgconf (~/.local, libtool as glibtool so Apple's libtool stays first), and Xcode's iOS
# platform. Xcode itself must already be installed and selected (it needs an Apple ID).
set -euo pipefail
FLUTTER_VERSION="${1:?usage: mac-vm-setup.sh <flutter-version>}"
RUBY_VERSION=3.4.5
LOCAL="$HOME/.local"
RUBY_DIR="$HOME/.rubies/portable-ruby/$RUBY_VERSION"
export PATH="$RUBY_DIR/bin:$LOCAL/bin:$HOME/dev/flutter/bin:$HOME/.cargo/bin:$PATH"
export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8
mkdir -p "$HOME/dev/src" "$LOCAL/bin" "$HOME/.rubies"
step() { printf '\n== %s\n' "$*"; }

step "Xcode"
if ! dev="$(xcode-select -p 2>/dev/null)" || [[ "$dev" != *Xcode*.app* ]] || ! xcodebuild -version >/dev/null 2>&1; then
  cat >&2 <<'EOF'
Xcode isn't installed, selected or licensed yet. Install the Universal Xcode 26.x .xip
(mac-vm-check.sh setup --xcode <path to .xip> copies and unpacks it), then run these in
the VM's Terminal (sudo asks for the VM user's password):
  sudo xcode-select -s /Applications/Xcode.app
  sudo xcodebuild -license accept
  sudo xcodebuild -runFirstLaunch
EOF
  exit 1
fi
xcodebuild -version | head -1

step "Rust"
if ! command -v rustup >/dev/null; then
  curl -fsSL https://sh.rustup.rs -o "$HOME/dev/src/rustup-init.sh"
  sh "$HOME/dev/src/rustup-init.sh" -y --profile minimal >/dev/null
fi
rustup update stable >/dev/null 2>&1 || true
rustup target add aarch64-apple-darwin aarch64-apple-ios >/dev/null 2>&1
rustc --version

step "Flutter $FLUTTER_VERSION"
have="$(flutter --version --machine 2>/dev/null | sed -n 's/.*"frameworkVersion": *"\([^"]*\)".*/\1/p' || true)"
if [ "$have" != "$FLUTTER_VERSION" ]; then
  # The x64 zip: the VM runs macOS on an Intel CPU.
  zip="$HOME/dev/src/flutter_macos_$FLUTTER_VERSION.zip"
  curl -fsSL --retry 3 -o "$zip" \
    "https://storage.googleapis.com/flutter_infra_release/releases/stable/macos/flutter_macos_$FLUTTER_VERSION-stable.zip"
  rm -rf "$HOME/dev/flutter" && unzip -q "$zip" -d "$HOME/dev" && rm -f "$zip"
fi
flutter config --no-analytics >/dev/null 2>&1 || true
flutter config --enable-macos-desktop >/dev/null
flutter --version 2>/dev/null | head -1

step "Ruby $RUBY_VERSION + CocoaPods"
if [ ! -x "$RUBY_DIR/bin/ruby" ]; then
  curl -fsSL --retry 3 -o "$HOME/dev/src/ruby.tar.gz" \
    "https://github.com/Homebrew/homebrew-portable-ruby/releases/download/$RUBY_VERSION/portable-ruby-$RUBY_VERSION.el_capitan.bottle.tar.gz"
  tar xzf "$HOME/dev/src/ruby.tar.gz" -C "$HOME/.rubies" && rm -f "$HOME/dev/src/ruby.tar.gz"
fi
command -v pod >/dev/null && [ "$(command -v pod)" = "$RUBY_DIR/bin/pod" ] ||
  "$RUBY_DIR/bin/gem" install --no-document cocoapods >/dev/null
echo "ruby $(ruby -e 'print RUBY_VERSION'), CocoaPods $(pod --version)"

step "autotools + pkg-config (for the iOS FFmpeg build)"
build_gnu() { # url, tarball name, folder, configure args...
  local url="$1" tarball="$2" dir="$3"; shift 3
  (cd "$HOME/dev/src" && { [ -f "$tarball" ] || curl -fsSL --retry 3 -o "$tarball" "$url"; } &&
    tar xf "$tarball" && cd "$dir" && ./configure --prefix="$LOCAL" -q "$@" >/dev/null &&
    make -s -j"$(sysctl -n hw.ncpu)" >/dev/null 2>&1 && make -s install >/dev/null 2>&1 &&
    cd .. && rm -rf "$dir" "$tarball")
  echo "built $dir"
}
[ -x "$LOCAL/bin/m4" ] || build_gnu https://ftp.gnu.org/gnu/m4/m4-1.4.19.tar.xz m4.tar.xz m4-1.4.19
[ -x "$LOCAL/bin/autoconf" ] || build_gnu https://ftp.gnu.org/gnu/autoconf/autoconf-2.72.tar.xz ac.tar.xz autoconf-2.72
[ -x "$LOCAL/bin/automake" ] || build_gnu https://ftp.gnu.org/gnu/automake/automake-1.17.tar.xz am.tar.xz automake-1.17
if [ ! -x "$LOCAL/bin/glibtoolize" ]; then
  build_gnu https://ftp.gnu.org/gnu/libtool/libtool-2.5.4.tar.xz lt.tar.xz libtool-2.5.4 --program-prefix=g
fi
ln -sf glibtoolize "$LOCAL/bin/libtoolize"
[ -x "$LOCAL/bin/pkgconf" ] || build_gnu https://distfiles.ariadne.space/pkgconf/pkgconf-2.3.0.tar.xz pc.tar.xz pkgconf-2.3.0
ln -sf pkgconf "$LOCAL/bin/pkg-config"
for t in autoconf automake libtoolize pkg-config; do printf '%s %s\n' "$t" "$("$t" --version | head -1 | awk '{print $NF}')"; done

step "Xcode's iOS platform"
# Without it Xcode offers no iOS destination ("Found no destinations for the scheme 'Runner'").
if xcrun simctl runtime list 2>/dev/null | grep -q 'iOS'; then
  echo "installed"
else
  echo "downloading (about 10 GB, no Apple ID needed) ..."
  xcodebuild -downloadPlatform iOS 2>&1 | tr '\r' '\n' | grep -v -E '^Downloading .*%' | tail -3
fi

step "Done: the VM is ready for tools/mac-vm-check.sh"
