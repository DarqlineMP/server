#!/usr/bin/env bash
# Builds the release archives of the server from its built binaries, run from the repository root:
#
#   bash packaging/package.sh <version> <linux binary> <windows binary> <output folder>
#
# Writes darqlinemp-server-<version>-linux-x86_64.tar.gz, darqlinemp-server-<version>-windows-x64.zip,
# darqlinemp-resources-<version>.tar.gz and .zip, and SHA256SUMS. Needs cargo-about (packaging/about.toml), tar, zip
# and sha256sum.
set -euo pipefail

if [ "$#" -ne 4 ]; then
    echo "usage: bash packaging/package.sh <version> <linux binary> <windows binary> <output folder>" >&2
    exit 2
fi
version=$1
linux_bin=$2
windows_bin=$3
out=$4

mkdir -p "$out"
out=$(cd "$out" && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

cargo about generate --locked --fail -c packaging/about.toml -o "$stage/THIRD_PARTY_LICENSES.html" packaging/about.hbs

# A server archive: the binary, the example configuration and the licenses, in a folder of the archive's name.
server_folder() {
    local dir=$stage/$1
    mkdir -p "$dir"
    cp "$2" "$dir/"
    cp server.toml LICENSE "$stage/THIRD_PARTY_LICENSES.html" "$dir/"
    chmod 0644 "$dir/server.toml" "$dir/LICENSE" "$dir/THIRD_PARTY_LICENSES.html"
}

linux=darqlinemp-server-$version-linux-x86_64
server_folder "$linux" "$linux_bin"
chmod 0755 "$stage/$linux/darqlinemp-server"
tar -C "$stage" --owner=0 --group=0 -czf "$out/$linux.tar.gz" "$linux"

windows=darqlinemp-server-$version-windows-x64
server_folder "$windows" "$windows_bin"
(cd "$stage" && zip -qr "$out/$windows.zip" "$windows")

# The starter resources apart from the server, so that an update of one leaves the other alone: tar.gz for Linux and
# the Pterodactyl installer, which has no unzip; zip for Windows. `gangwars` is still in development and stays out.
resources=darqlinemp-resources-$version
tar --owner=0 --group=0 --exclude='resources/*/maps/.autosave' --exclude='resources/gangwars' \
    -czf "$out/$resources.tar.gz" resources
zip -qr "$out/$resources.zip" resources -x 'resources/*/maps/.autosave/*' 'resources/gangwars/*'

(cd "$out" && sha256sum -- *.tar.gz *.zip > SHA256SUMS)
echo "archives in $out:"
cat "$out/SHA256SUMS"
