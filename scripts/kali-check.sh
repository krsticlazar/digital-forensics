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

# Loop-device smoke test of the acquire.sh partition branch (synthetic file image only, never a real device).
# WARN and skip when sudo/losetup/sfdisk or the partition node is unavailable; FAIL only on a real mismatch.
smoke_acquire_partition() {
    local sector=512 start=2048 count=14336 tmp loop='' want got
    for tool in sudo sfdisk dd truncate; do
        command -v "$tool" >/dev/null 2>&1 || { printf 'WARN: smoke test skipped, %s missing\n' "$tool"; return 0; }
    done
    sudo -n true 2>/dev/null || sudo -v 2>/dev/null || { printf 'WARN: smoke test skipped, sudo not available\n'; return 0; }
    tmp=$(mktemp -d)
    trap '[[ -z $loop ]] || sudo losetup -d "$loop"; sudo rm -rf -- "$tmp"' RETURN
    truncate -s 8M "$tmp/disk.img" || return 1
    printf 'label: dos\nstart=%s, size=%s, type=83\n' "$start" "$count" | sfdisk -q "$tmp/disk.img" ||
        { printf 'WARN: smoke test skipped, sfdisk failed\n'; return 0; }
    # random content so the hash proves the partition region was read
    dd if=/dev/urandom of="$tmp/disk.img" bs=$sector seek=$start count=$count conv=notrunc status=none || return 1
    loop=$(sudo losetup -P --find --show "$tmp/disk.img") ||
        { loop=''; printf 'WARN: smoke test skipped, losetup failed\n'; return 0; }
    for _ in 1 2 3 4 5 6 7 8 9 10; do [[ -b ${loop}p1 ]] && break; sleep 0.5; done
    [[ -b ${loop}p1 ]] || { printf 'WARN: smoke test skipped, %sp1 did not appear\n' "$loop"; return 0; }
    sudo blockdev --setrw "${loop}p1" || return 1 # new loops default to RO=1; start writable so the restore is observable
    printf '%sp1\n' "$loop" | sudo "$repo_root/scripts/acquire.sh" "${loop}p1" "$tmp/p1.dd" ||
        { printf 'SMOKE acquire partition: FAIL (acquire.sh exited non-zero)\n'; return 1; }
    [[ $(sudo blockdev --getro "${loop}p1") == 0 ]] ||
        { printf 'SMOKE acquire partition: FAIL (RO state not restored)\n'; return 1; }
    want=$(dd if="$tmp/disk.img" bs=$sector skip=$start count=$count status=none | sha256sum | cut -d' ' -f1) || return 1
    got=$(sudo sha256sum "$tmp/p1.dd" | cut -d' ' -f1) || return 1
    if [[ $got == "$want" ]]; then
        printf 'SMOKE acquire partition: PASS sha256=%s\n' "$got"
    else
        printf 'SMOKE acquire partition: FAIL image=%s expected=%s\n' "$got" "$want"
        return 1
    fi
}
smoke_acquire_partition
