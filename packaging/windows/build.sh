#!/bin/sh
# Build the Windows setup of the last commit (or of the commit given) in a
# container (Docker). Result: target/windows/
set -eu
cd "$(dirname "$0")/../.."
commit=${1:-HEAD}
v=$(git show "$commit:Cargo.toml" | sed -n 's/^version = "\(.*\)"$/\1/p')
[ -n "${1:-}" ] || [ -z "$(git status --porcelain)" ] || echo "note: uncommitted changes are not in the setup" >&2
mkdir -p target/windows
git archive -o target/windows/source.tar "$commit"
docker run --rm -v "$PWD/target/windows:/out" rust:1-trixie sh -euc "
    trap 'chown -R $(id -u):$(id -g) /out' EXIT
    apt-get -qq update && apt-get -qq install -y --no-install-recommends gcc-mingw-w64-x86-64 nsis > /dev/null
    rustup -q target add x86_64-pc-windows-gnu
    mkdir /src && cd /src && tar -xf /out/source.tar && cd packaging/windows
    sed -i 's/@VERSION@/$v/; s/@NUMBERS@/$(echo "$v" | tr . ,),0/' resources.rc
    x86_64-w64-mingw32-windres resources.rc resources.o
    cargo rustc --release --locked --target x86_64-pc-windows-gnu -- \
        -C strip=symbols -C link-arg=\$PWD/resources.o
    # the same program twice: for the command line, and for the start menu,
    # where Windows would open a console next to the window
    cp /src/target/x86_64-pc-windows-gnu/release/dl120th.exe .
    x86_64-w64-mingw32-objcopy --subsystem windows dl120th.exe open-dl120th.exe
    cp /src/LICENSE-MIT /src/LICENSE-APACHE /src/THIRD-PARTY-LICENSES.txt .
    makensis -V2 -WX -INPUTCHARSET UTF8 -DVERSION=$v -DFILES=. setup.nsi
    cp open-dl120th-$v-setup.exe dl120th.exe open-dl120th.exe /out"
ls "target/windows/open-dl120th-$v-setup.exe"
