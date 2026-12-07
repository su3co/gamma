#!/usr/bin/env bash
# End-to-end test of the update flow against a local, signed test feed:
#   install version A, publish version B to a feed, update A -> B (download,
#   signature check, install), check probation, roll back to A by hand, update
#   again, then let two "failed" starts trigger the automatic rollback.
#
#   scripts/test-update.sh            # macOS (.app), Linux (AppImage) or Windows (installer, Git Bash)
#
# On Windows version A is installed for the current user (%LOCALAPPDATA%\gamma,
# replacing an installation there), and the installer of an update finishes
# after `--self-update` has returned: the script waits for it.
#
# Needs a test signing key pair (never a production key):
#   npx tauri signer generate --ci -p "" -w <dir>/test-updater.key
#   GAMMA_TEST_KEY=<dir>/test-updater.key scripts/test-update.sh
#
# GAMMA_TEST_KEEP=<dir>: keep version A's package and the (untampered) feed
# there, to try the update by hand (serve the feed folder at 127.0.0.1:$PORT).
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
KEY=${GAMMA_TEST_KEY:?set GAMMA_TEST_KEY to a test minisign private key (its .pub next to it)}
WORK=$(cd "$(mktemp -d)" && pwd -P)
PY=python3
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) WIN=1; WORK=$(cygpath -m "$WORK"); PY=python;; *) WIN=0;; esac
PORT=${GAMMA_TEST_FEED_PORT:-18400}
export GAMMA_DATA_DIR="$WORK/data"
SERVER=
trap '[ -n "$SERVER" ] && kill $SERVER 2>/dev/null || true' EXIT

build() { # version
  GAMMA_VERSION=$1 GAMMA_UPDATE_BASE="http://127.0.0.1:$PORT" GAMMA_UPDATER_PUBKEY_FILE="$KEY.pub" \
    TAURI_SIGNING_PRIVATE_KEY_PATH="$KEY" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" scripts/package.sh >"$WORK/build-$1.log" 2>&1 \
    || { tail -30 "$WORK/build-$1.log"; exit 1; }
  echo "== built $1"
}

case "$(uname -s)" in
  Darwin)
    build 0.9.0
    mkdir -p "$WORK/Applications"; ditto target/release/bundle/macos/gamma.app "$WORK/Applications/gamma.app"
    APP="$WORK/Applications/gamma.app/Contents/MacOS/gamma-app"
    build 0.9.1
    ART=target/release/bundle/macos/gamma.app.tar.gz; PLAT=darwin-aarch64 ;;
  Linux)
    build 0.9.0
    T=${CARGO_TARGET_DIR:-target}
    cp "$T"/release/bundle/appimage/*_0.9.0_*.AppImage "$WORK/gamma.AppImage"; chmod +x "$WORK/gamma.AppImage"
    APP="$WORK/gamma.AppImage"; export APPIMAGE="$WORK/gamma.AppImage" APPIMAGE_EXTRACT_AND_RUN=1
    build 0.9.1
    ART=$(ls "$T"/release/bundle/appimage/*_0.9.1_*.AppImage); PLAT="linux-$(uname -m)" ;;
  MINGW*|MSYS*|CYGWIN*)
    build 0.9.0
    T=${CARGO_TARGET_DIR:-target}
    cp "$T"/release/bundle/nsis/gamma_0.9.0_x64-setup.exe "$WORK/"
    # (MSYS2_ARG_CONV_EXCL: Git Bash would turn /S into the path S:/, and the installer would
    # wait for clicks in its wizard)
    MSYS2_ARG_CONV_EXCL='*' timeout 300 "$WORK"/gamma_0.9.0_x64-setup.exe /S \
      || { echo "FAILED: installing 0.9.0 (exit $?); running now:"; tasklist; exit 1; }
    APP="$(cygpath -u "$LOCALAPPDATA")/gamma/gamma-app.exe"
    [ -x "$APP" ] || { echo "FAILED: the installer did not install $APP"; exit 1; }
    build 0.9.1
    ART="$T/release/bundle/nsis/gamma_0.9.1_x64-setup.exe"; PLAT=windows-x86_64 ;;
esac
$PY packaging/make-feed.py --version 0.9.1 --channel stable --notes CHANGELOG.md --base "http://127.0.0.1:$PORT" --artifact "$PLAT=$ART" --out "$WORK/feed" >/dev/null
(cd "$WORK/feed" && exec $PY -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) & SERVER=$!
sleep 1

if [ -n "${GAMMA_TEST_KEEP:-}" ]; then
  mkdir -p "$GAMMA_TEST_KEEP"
  cp -R "$WORK/feed" "$GAMMA_TEST_KEEP/"
  case "$(uname -s)" in
    Darwin) ditto "$WORK/Applications/gamma.app" "$GAMMA_TEST_KEEP/gamma.app" ;;
    Linux) cp "$WORK/gamma.AppImage" "$GAMMA_TEST_KEEP/" ;;
    *) cp "$WORK"/gamma_0.9.0_x64-setup.exe "$GAMMA_TEST_KEEP/" ;;
  esac
fi

step() { echo "\$ gamma-app $*"; "$APP" "$@"; }
v() { "$APP" --version-info | $PY -c "import json,sys; print(json.load(sys.stdin)['version'])"; }
fail() { echo "FAILED: $*"; exit 1; }
# after a rollback the kept copy is the installed version: nothing stays behind
kept_gone() { [ -z "$(ls -A "$GAMMA_DATA_DIR/updates/previous" 2>/dev/null)" ] || fail "the kept copy stayed after the rollback"; }
# Windows: the installer that `--self-update` started has finished (the version it
# lists under Settings > Apps is the new one and no installer runs any more)
installed() { # version
  [ "$WIN" = 1 ] || return 0
  local i
  for i in $(seq 1 180); do
    if [ "$(MSYS2_ARG_CONV_EXCL='*' powershell -NoProfile -Command "(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\gamma').DisplayVersion" | tr -d '\r')" = "$1" ] \
      && ! MSYS2_ARG_CONV_EXCL='*' powershell -NoProfile -Command "if (Get-Process -Name 'gamma-*-installer' -ErrorAction SilentlyContinue) { exit 0 } else { exit 1 }"; then
      return 0
    fi
    sleep 1
  done
  tasklist
  fail "the installer of $1 did not finish"
}

echo "== installed: $(v)"
step --check-update stable
HUB=
if [ "$WIN" = 1 ]; then
  # a hub running from gamma's folder, as the desktop app leaves one: Windows does not let a
  # running program be replaced, so the installer of the update has to stop it
  "$(dirname "$APP")/gamma.exe" hub --idle-exit-min 10 >/dev/null 2>&1 & HUB=$!
  sleep 3
  kill -0 "$HUB" 2>/dev/null || fail "the hub did not start"
fi
step --self-update stable
installed 0.9.1
[ "$(v)" = "0.9.1" ] || fail "update did not install"
if [ -n "$HUB" ]; then
  ! kill -0 "$HUB" 2>/dev/null || fail "the update left the hub running"
  echo "== the installer stopped the running hub"
fi
echo "== after update: 0.9.1, on probation"
step --rollback
[ "$(v)" = "0.9.0" ] || fail "manual rollback"
kept_gone
echo "== manual rollback: 0.9.0"
step --self-update stable >/dev/null
installed 0.9.1
[ "$(v)" = "0.9.1" ] || fail "second update"
# two launches that never report a healthy start (--version-info opens no window):
# the version-info calls above already count; the next start restores the kept version
for i in 1 2 3; do "$APP" --version-info >/dev/null || true; done
[ "$(v)" = "0.9.0" ] || fail "automatic rollback after failed starts"
kept_gone
echo "== automatic rollback after failed starts: 0.9.0"
# a tampered signature is refused
$PY - "$WORK/feed/stable/latest.json" <<'PY'
import json, sys, base64
p = sys.argv[1]; f = json.load(open(p))
for k, v in f["platforms"].items():
    raw = base64.b64decode(v["signature"]).decode().splitlines()
    sig = bytearray(base64.b64decode(raw[1])); sig[-1] ^= 1
    raw[1] = base64.b64encode(bytes(sig)).decode()
    v["signature"] = base64.b64encode(("\n".join(raw) + "\n").encode()).decode()
json.dump(f, open(p, "w"))
PY
out=$("$APP" --self-update stable || true)
echo "$out"
echo "$out" | grep -qi "signature" || fail "a bad signature was not refused"
[ "$(v)" = "0.9.0" ] || fail "bad update changed the installation"
echo "== tampered signature refused, installation unchanged"
echo "ALL UPDATE CHECKS PASSED ($(uname -s) $(uname -m))"
# stop the feed server first: Windows does not remove a folder a running program is in
kill "$SERVER" 2>/dev/null || true; wait "$SERVER" 2>/dev/null || true; SERVER=
rm -rf "$WORK"
