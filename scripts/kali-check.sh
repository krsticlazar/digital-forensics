#!/usr/bin/env bash
set -euo pipefail
export TZ=UTC

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
log_dir="$HOME/df-logs"
mkdir -p "$log_dir"
log_file="$log_dir/kali-check-$(date -u +%Y%m%dT%H%M%SZ).log"
exec > >(tee "$log_file") 2>&1
trap 'status=$?; trap - EXIT; if (( status == 0 )); then printf "RESULT: PASS\n"; else printf "RESULT: FAIL\n"; fi; exit "$status"' EXIT

cd "$repo_root"
git pull --ff-only || printf 'WARN: git pull --ff-only failed (local edits or detached HEAD); checks run on the current tree\n'

for tool in fls istat fsstat mmls mactime sha256sum losetup blockdev; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf 'ERROR: required tool missing: %s\n' "$tool" >&2
        exit 1
    fi
done

for tool in ewfacquire ewfverify mkfs.vfat mkfs.exfat mkfs.ntfs; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf 'WARN: optional tool missing: %s\n' "$tool"
    fi
done

fls -V
fls -i list || { status=$?; if (( status != 1 )); then exit "$status"; fi; }
cargo --version
rustc --version
cargo build
cargo test
