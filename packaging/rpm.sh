#!/bin/sh
# Build the RPM of the last commit in an openSUSE Leap 16.0 container (Docker), with its
# dependencies vendored so the build itself runs offline. What is built there also runs on
# Tumbleweed and Fedora, whose glibc is newer. Result: target/rpm/
set -eu
cd "$(dirname "$0")/.."
n=open-dl120th
v=$(git show HEAD:packaging/$n.spec | sed -n 's/^Version: *//p')
git show HEAD:Cargo.toml | grep -qx "version = \"$v\"" ||
    { echo "spec version $v differs from Cargo.toml" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || echo "note: uncommitted changes are not in the RPM" >&2
mkdir -p target/rpm
git archive --prefix="$n-$v/" -o "target/rpm/$n-$v.tar.gz" HEAD
docker run --rm -v "$PWD/target/rpm:/out" registry.opensuse.org/opensuse/leap:16.0 sh -euc "
    trap 'chown -R $(id -u):$(id -g) /out' EXIT
    zypper -n -q in cargo-packaging rpm-build zstd
    cd /tmp && tar -xf /out/$n-$v.tar.gz && cd $n-$v
    mkdir .cargo && cargo vendor --locked -q > .cargo/config.toml
    tar --zstd -cf /out/vendor.tar.zst vendor .cargo
    rpmbuild -bb --define '_sourcedir /out' --define '_rpmdir /out' packaging/$n.spec"
ls target/rpm/*/"$n-$v"-*.rpm
