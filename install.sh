#!/bin/sh
set -eu

REPO="jonathan-dunn-telus/agent-memory"
BIN="agent-memory"
VERSION="${VERSION:-latest}"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"

case "$(uname -s)" in
  Darwin) os="apple-darwin" ;;
  Linux) os="unknown-linux-gnu" ;;
  *)
    echo "unsupported OS: $(uname -s). Download a release asset instead." >&2
    exit 1
    ;;
esac

case "$(uname -m)" in
  arm64 | aarch64) arch="aarch64" ;;
  x86_64 | amd64) arch="x86_64" ;;
  *)
    echo "unsupported architecture: $(uname -m). Download a release asset instead." >&2
    exit 1
    ;;
esac

target="${arch}-${os}"
if [ "$VERSION" = "latest" ]; then
  base="https://github.com/${REPO}/releases/latest/download"
else
  base="https://github.com/${REPO}/releases/download/${VERSION}"
fi
asset="${BIN}-${target}.tar.gz"
url="${base}/${asset}"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

echo "Downloading ${url}"
if ! curl -fsSL "$url" -o "${tmp}/${asset}"; then
  echo "download failed: ${url}" >&2
  echo "Check https://github.com/${REPO}/releases for an available build." >&2
  exit 1
fi

tar -xzf "${tmp}/${asset}" -C "$tmp"
mkdir -p "$INSTALL_DIR"
install -m 755 "${tmp}/${BIN}" "${INSTALL_DIR}/${BIN}"

echo "Installed ${INSTALL_DIR}/${BIN}"
echo

if [ "${SETUP:-1}" = "0" ]; then
  case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *) echo "Add ${INSTALL_DIR} to PATH, then restart your shell." ;;
  esac
  echo "Next:"
  echo "  ${BIN} doctor"
  echo "  ${BIN} install"
else
  echo "Running first-run setup..."
  "${INSTALL_DIR}/${BIN}" install
fi
