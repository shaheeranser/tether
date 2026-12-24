#!/usr/bin/env bash
# Tether installer (v0.1.0 beta).
#
#   curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash
#
# Downloads the prebuilt release archive (tether + tetherd) for this OS and
# architecture, verifies it against the published SHA-256 checksums, and
# installs both binaries. No Rust toolchain or build step is involved.
# Everything is fail-fast: any error aborts non-zero and leaves no partial
# install.
#
# Overrides (environment or the matching flag after `bash -s --`):
#   TETHER_VERSION            release tag, or "latest" (default: v0.1.0)
#   TETHER_INSTALL_DIR        target bin directory (default: $HOME/.local/bin)
#   TETHER_RELEASE_BASE_URL   release base URL (default: GitHub releases)
#   TETHER_UNIT_DIR           systemd --user unit dir (default: ~/.config/systemd/user)
#   TETHER_CONFIG_DIR         config dir removed by --purge (default: ~/.config/tether)
#   TETHER_DATA_DIR           data dir removed by --purge (default: ~/.local/share/tether)
#   TETHER_OS / TETHER_ARCH   override detection (for cross-installs and tests)
#   --uninstall               remove tether, tetherd, and the systemd user unit
#   --purge                   with --uninstall, also remove config and SQLite data dirs
#   --service                 also install and enable the systemd --user unit

set -eu

OWNER="shaheeranser"
REPO="tether"

RELEASE_BASE="${TETHER_RELEASE_BASE_URL:-https://github.com/${OWNER}/${REPO}/releases}"
VERSION="${TETHER_VERSION:-v0.1.0}"
INSTALL_DIR="${TETHER_INSTALL_DIR:-$HOME/.local/bin}"
XDG_CONFIG_BASE="${XDG_CONFIG_HOME:-$HOME/.config}"
XDG_DATA_BASE="${XDG_DATA_HOME:-$HOME/.local/share}"
UNIT_DIR="${TETHER_UNIT_DIR:-${XDG_CONFIG_BASE}/systemd/user}"
CONFIG_DIR="${TETHER_CONFIG_DIR:-${XDG_CONFIG_BASE}/tether}"
DATA_DIR="${TETHER_DATA_DIR:-${XDG_DATA_BASE}/tether}"
UNINSTALL=0
PURGE=0
SERVICE=0

UNIT_NAME="tetherd.service"
MARKER_START="# >>> tether installer >>>"
MARKER_END="# <<< tether installer <<<"

tmp=""
STAGE_TETHER=""
STAGE_TETHERD=""

cleanup() {
	if [ -n "$tmp" ]; then
		rm -rf "$tmp"
	fi
	if [ -n "$STAGE_TETHER" ]; then
		rm -f "$STAGE_TETHER"
	fi
	if [ -n "$STAGE_TETHERD" ]; then
		rm -f "$STAGE_TETHERD"
	fi
}
trap cleanup EXIT INT TERM

die() {
	echo "tether installer: $*" >&2
	exit 1
}

usage() {
	cat <<'EOF'
Install Tether (v0.1.0 beta) from a release, or remove it.

Usage:
  curl -fsSL <url> | bash [-s -- <flags>]

Flags:
  --version VERSION   release tag to install, or "latest" (default: v0.1.0)
  --dir DIR           install tether and tetherd into DIR (default: ~/.local/bin)
  --release-base URL  release base URL to fetch from
  --service           also install and enable the systemd --user unit
  --uninstall         remove tether, tetherd, and the systemd user unit
  --purge             with --uninstall, also remove config and SQLite data dirs
  -h, --help          show this help
EOF
}

while [ $# -gt 0 ]; do
	case "$1" in
	--version) [ $# -ge 2 ] || die "--version needs a value"; VERSION="$2"; shift 2 ;;
	--version=*) VERSION="${1#*=}"; shift ;;
	--dir) [ $# -ge 2 ] || die "--dir needs a value"; INSTALL_DIR="$2"; shift 2 ;;
	--dir=*) INSTALL_DIR="${1#*=}"; shift ;;
	--release-base) [ $# -ge 2 ] || die "--release-base needs a value"; RELEASE_BASE="$2"; shift 2 ;;
	--release-base=*) RELEASE_BASE="${1#*=}"; shift ;;
	--service) SERVICE=1; shift ;;
	--uninstall) UNINSTALL=1; shift ;;
	--purge) PURGE=1; shift ;;
	-h | --help) usage; exit 0 ;;
	*) die "unknown option: $1 (try --help)" ;;
	esac
done

[ "$PURGE" = 1 ] && UNINSTALL=1

# fetch downloads url to dest using curl or wget.
fetch() {
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL "$1" -o "$2"
	elif command -v wget >/dev/null 2>&1; then
		wget -qO "$2" "$1"
	else
		die "need curl or wget to download the release"
	fi
}

# sha256 prints the SHA-256 of a file.
sha256() {
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$1" | awk '{print $1}'
	elif command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$1" | awk '{print $1}'
	else
		die "need sha256sum or shasum to verify the download"
	fi
}

# verify checks that file's digest matches the entry for name in checksums.txt,
# aborting on any mismatch or missing entry.
verify() {
	file="$1"
	name="$2"
	want=$(awk -v a="$name" '{ n=$2; sub(/^\*/, "", n); if (n == a) print $1 }' "$CHECKSUMS")
	[ -n "$want" ] || die "no published checksum for $name"
	got=$(sha256 "$file")
	[ "$want" = "$got" ] || die "checksum mismatch for $name: expected $want, got $got"
}

remove_path_block() {
	profile="$HOME/.profile"
	[ -f "$profile" ] || return 0
	if grep -qF "$MARKER_START" "$profile"; then
		sed -i.bak "/^${MARKER_START}\$/,/^${MARKER_END}\$/d" "$profile" 2>/dev/null || true
		rm -f "$profile.bak"
	fi
}

uninstall() {
	rm -f "$INSTALL_DIR/tether" || die "cannot remove $INSTALL_DIR/tether (try sudo)"
	rm -f "$INSTALL_DIR/tetherd" || die "cannot remove $INSTALL_DIR/tetherd (try sudo)"
	if command -v systemctl >/dev/null 2>&1; then
		systemctl --user disable --now "$UNIT_NAME" >/dev/null 2>&1 || true
	fi
	rm -f "$UNIT_DIR/$UNIT_NAME" || die "cannot remove $UNIT_DIR/$UNIT_NAME"
	if command -v systemctl >/dev/null 2>&1; then
		systemctl --user daemon-reload >/dev/null 2>&1 || true
	fi
	remove_path_block
	if [ "$PURGE" = 1 ]; then
		if [ -n "$CONFIG_DIR" ] && [ "$CONFIG_DIR" != "/" ]; then
			rm -rf "$CONFIG_DIR" || die "cannot remove config directory $CONFIG_DIR"
		fi
		if [ -n "$DATA_DIR" ] && [ "$DATA_DIR" != "/" ]; then
			rm -rf "$DATA_DIR" || die "cannot remove data directory $DATA_DIR"
		fi
		echo "Removed config ($CONFIG_DIR) and data ($DATA_DIR)."
	else
		echo "Left config ($CONFIG_DIR) and data ($DATA_DIR) intact (use --purge to remove them)."
	fi
	echo "Uninstalled tether and tetherd."
}

if [ "$UNINSTALL" = 1 ]; then
	uninstall
	exit 0
fi

os="${TETHER_OS:-$(uname -s | tr '[:upper:]' '[:lower:]')}"
case "$os" in
linux | darwin) ;;
*) die "unsupported operating system: $os (only linux and darwin builds are published)" ;;
esac

arch="${TETHER_ARCH:-$(uname -m)}"
case "$arch" in
x86_64 | amd64) arch=amd64 ;;
aarch64 | arm64) arch=arm64 ;;
*) die "unsupported architecture: $arch (only amd64 and arm64 builds are published)" ;;
esac

asset="tether_${os}_${arch}.tar.gz"
if [ "$VERSION" = latest ]; then
	release_url="${RELEASE_BASE}/latest/download"
else
	release_url="${RELEASE_BASE}/download/${VERSION}"
fi

tmp=$(mktemp -d) || die "cannot create a temporary directory"

CHECKSUMS="$tmp/checksums.txt"
fetch "${release_url}/checksums.txt" "$CHECKSUMS" || die "cannot download checksums from ${release_url}"
fetch "${release_url}/${asset}" "$tmp/${asset}" || die "cannot download ${asset} (is ${VERSION} published for ${os}/${arch}?)"
verify "$tmp/${asset}" "$asset"

tar -xzf "$tmp/${asset}" -C "$tmp" || die "cannot extract ${asset}"
[ -f "$tmp/tether" ] || die "${asset} did not contain a tether binary"
[ -f "$tmp/tetherd" ] || die "${asset} did not contain a tetherd binary"

mkdir -p "$INSTALL_DIR" 2>/dev/null || die "cannot create $INSTALL_DIR (try sudo, or set TETHER_INSTALL_DIR)"
STAGE_TETHER="$INSTALL_DIR/.tether.tmp.$$"
STAGE_TETHERD="$INSTALL_DIR/.tetherd.tmp.$$"
cp "$tmp/tether" "$STAGE_TETHER" || die "cannot write to $INSTALL_DIR (try sudo, or set TETHER_INSTALL_DIR)"
cp "$tmp/tetherd" "$STAGE_TETHERD" || die "cannot write to $INSTALL_DIR (try sudo, or set TETHER_INSTALL_DIR)"
chmod 0755 "$STAGE_TETHER" "$STAGE_TETHERD"
mv -f "$STAGE_TETHER" "$INSTALL_DIR/tether" || die "cannot install $INSTALL_DIR/tether"
STAGE_TETHER=""
mv -f "$STAGE_TETHERD" "$INSTALL_DIR/tetherd" || die "cannot install $INSTALL_DIR/tetherd"
STAGE_TETHERD=""

# Make the binaries reachable from PATH. A system directory is normally already
# on PATH; a per-user one is added through a marked block the uninstall reverses.
case ":$PATH:" in
*":$INSTALL_DIR:"*) ;;
*)
	profile="$HOME/.profile"
	if [ -f "$profile" ] && grep -qF "$MARKER_START" "$profile"; then
		:
	else
		{
			echo ""
			echo "$MARKER_START"
			echo "export PATH=\"$INSTALL_DIR:\$PATH\""
			echo "$MARKER_END"
		} >>"$profile"
		echo "Added $INSTALL_DIR to PATH in $profile; restart your shell or run: export PATH=\"$INSTALL_DIR:\$PATH\""
	fi
	;;
esac

if [ "$SERVICE" = 1 ]; then
	if ! command -v systemctl >/dev/null 2>&1; then
		echo "systemctl not found; skipping the service install." >&2
	else
		fetch "${release_url}/${UNIT_NAME}" "$tmp/${UNIT_NAME}" || die "cannot download ${UNIT_NAME}"
		verify "$tmp/${UNIT_NAME}" "$UNIT_NAME"
		awk -v bin="${INSTALL_DIR}/tetherd" '{
			if ($0 ~ /^ExecStart=/) print "ExecStart=" bin;
			else print $0;
		}' "$tmp/${UNIT_NAME}" >"$tmp/${UNIT_NAME}.rendered"
		mkdir -p "$UNIT_DIR" 2>/dev/null || die "cannot create $UNIT_DIR"
		cp "$tmp/${UNIT_NAME}.rendered" "$UNIT_DIR/${UNIT_NAME}" || die "cannot write $UNIT_DIR/${UNIT_NAME}"
		systemctl --user daemon-reload || die "systemctl --user daemon-reload failed"
		systemctl --user enable --now "$UNIT_NAME" || die "systemctl --user enable --now $UNIT_NAME failed"
		echo "Installed and enabled the systemd user unit (${UNIT_DIR}/${UNIT_NAME})."
	fi
fi

echo "Installed tether and tetherd ${VERSION} (beta) to ${INSTALL_DIR}."
if [ "$SERVICE" = 1 ]; then
	echo "Next: run 'tether init' inside a git repository, then check 'tether status'."
else
	echo "Next: start 'tetherd' (or run 'tether daemon install'), then run 'tether init' inside a git repo."
fi
