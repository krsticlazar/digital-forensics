#!/usr/bin/env bash
# Phase 1.4: acquire a RAW image (and optional E01) from an unmounted block device (disk, partition or loop).
# The device is only ever read: it appears as dd if=, sha256sum, blockdev and ewfacquire input.
# Usage: sudo scripts/acquire.sh <BLOCK_DEVICE> <OUT_IMAGE> [--e01]
set -euo pipefail
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
umask 077

die() { echo "REFUSED: $*" >&2; exit 2; }
[ $# -ge 2 ] && [ $# -le 3 ] || die "usage: $0 <BLOCK_DEVICE> <OUT_IMAGE> [--e01]"
DEV_ARG=$1 OUT_ARG=$2 E01=0
if [ $# -eq 3 ]; then [ "$3" = "--e01" ] || die "unknown option: $3"; E01=1; fi
[ "$(id -u)" -eq 0 ] || die "run as root (blockdev --setro needs it)"
for t in blockdev sha256sum dd lsblk findmnt realpath stat truncate; do command -v "$t" >/dev/null || die "missing tool: $t"; done
if [ "$E01" -eq 1 ]; then for t in ewfacquire ewfverify; do command -v "$t" >/dev/null || die "missing tool: $t"; done; fi

# --- source checks ---
# only stable udev links are followed; the resolved node is what gets checked and used
if [ -L "$DEV_ARG" ]; then
  case "$DEV_ARG" in /dev/disk/by-id/*|/dev/disk/by-path/*) ;; *) die "source is a symlink outside /dev/disk/by-id|by-path: $DEV_ARG" ;; esac
fi
DEV=$(realpath -e -- "$DEV_ARG") || die "source does not exist: $DEV_ARG"
[ "$DEV" = "$DEV_ARG" ] || echo "Resolved $DEV_ARG -> $DEV"
case "$DEV" in /dev/*) ;; *) die "source must be under /dev: $DEV" ;; esac
[ -b "$DEV" ] || die "not a block device: $DEV"
# lsblk lists the device and all children; any mountpoint (or swap) refuses
MP=$(lsblk -nr -o MOUNTPOINTS "$DEV" | tr -d '[:space:]') || die "cannot check source mountpoints: $DEV"
[ -z "$MP" ] || die "$DEV or one of its partitions is mounted/in use"
findmnt -rn -S "$DEV" >/dev/null && die "$DEV is mounted"
# Only loop devices, whole removable/USB/SD disks, or partitions of such disks, excluding system drives.
DEVICE_INFO=$(lsblk -dn -o TYPE,RM,TRAN "$DEV") || die "cannot identify source: $DEV"
read -r DTYPE DRM DTRAN <<< "$DEVICE_INFO"
DISK=$DEV
if [ "$DTYPE" = "part" ]; then
  # a partition inherits the checks of its parent disk, including every sibling partition's mounts
  PK=$(lsblk -dnr -o PKNAME "$DEV") && [ -n "$PK" ] || die "cannot identify parent disk of $DEV"
  DISK=/dev/$PK
  [ -b "$DISK" ] || die "parent disk is not a block device: $DISK"
  MP=$(lsblk -nr -o MOUNTPOINTS "$DISK" | tr -d '[:space:]') || die "cannot check parent mountpoints: $DISK"
  [ -z "$MP" ] || die "$DISK or one of its partitions is mounted/in use"
  DEVICE_INFO=$(lsblk -dn -o TYPE,RM,TRAN "$DISK") || die "cannot identify parent disk: $DISK"
  read -r DTYPE DRM DTRAN <<< "$DEVICE_INFO"
  [ "$DTYPE" != "part" ] || die "parent of a partition is a partition: $DISK"
fi
case "$DTYPE" in
  loop) ;;
  disk)
    if [ "$DRM" != "1" ] && [ "$DTRAN" != "usb" ]; then
      [[ "$DISK" =~ ^/dev/mmcblk[0-9]+$ ]] &&
        SD_TYPE=$(cat "/sys/block/${DISK##*/}/device/type" 2>/dev/null) &&
        [ "$SD_TYPE" = "SD" ] || die "$DISK is not removable/USB/SD; refusing possible system disk"
    fi ;;
  *) die "unsupported device type: $DTYPE (use a disk, a partition of one, or a loop device)" ;;
esac
for m in / /boot /boot/efi /home; do
  [ -e "$m" ] || continue
  s=$(findmnt -n -o SOURCE -T "$m") || die "cannot identify system mount $m"
  s=${s%%\[*}
  case "$s" in /dev/*) ;; *) continue ;; esac
  [ -b "$s" ] || die "cannot resolve block source for system mount $m: $s"
  SYSTEM_DEVICES=$(lsblk -nrp -s -o NAME "$s") || die "cannot identify ancestry for system mount $m"
  grep -Fxq -- "$DEV" <<< "$SYSTEM_DEVICES" && die "$DEV backs system mount $m"
  grep -Fxq -- "$DISK" <<< "$SYSTEM_DEVICES" && die "$DISK (parent of $DEV) backs system mount $m"
done
echo "Source: $DEV"; lsblk -o NAME,SIZE,TYPE,RO,MODEL,TRAN "$DEV"
read -r -p "Retype the device path to confirm [$DEV]: " ANS
[ "$ANS" = "$DEV" ] || die "confirmation does not match"

# --- destination checks ---
[ ! -L "$OUT_ARG" ] || die "output is a symlink: $OUT_ARG"
[ ! -e "$OUT_ARG" ] || die "output already exists: $OUT_ARG"
OUT_DIR=$(realpath -e -- "$(dirname -- "$OUT_ARG")") || die "output directory missing"
OUT_NAME=$(basename -- "$OUT_ARG")
OUT="$OUT_DIR/$OUT_NAME"
case "$OUT" in /dev|/dev/*) die "output under /dev" ;; esac
[ -w "$OUT_DIR" ] || die "output directory not writable"
# raw name ending in .E01 would equal the ewfacquire output name (<stem>.E01) and overwrite the raw file
if [ "$E01" -eq 1 ] && [[ "${OUT_NAME,,}" == *.e01 ]]; then die "with --e01 the raw name must not end in .E01 (collides with the E01 output); use e.g. ${OUT_NAME%.*}.dd"; fi
OUT_STEM=${OUT_NAME%.*}
OUT_BASE=$OUT.e01
if [ -n "$OUT_STEM" ] && [ "$OUT_STEM" != "$OUT_NAME" ]; then OUT_BASE="$OUT_DIR/$OUT_STEM"; fi
LOG=$OUT.log
[ ! -e "$LOG" ] && [ ! -L "$LOG" ] || die "log already exists: $LOG"
if [ "$E01" -eq 1 ]; then
  for f in "$OUT_BASE".E01 "$OUT_BASE".Ex01; do [ ! -e "$f" ] || die "E01 output exists: $f"; done
fi
# output must not live on the source device or any of its partitions
FS_SRC=$(findmnt -n -o SOURCE -T "$OUT_DIR" || true)
if [ -n "$FS_SRC" ] && [ -b "$FS_SRC" ]; then
  FS_SRC=$(realpath -e -- "$FS_SRC")
  [ "$FS_SRC" != "$DEV" ] || die "output directory is on the source device"
  lsblk -nrp -o NAME "$DEV" | grep -Fxq -- "$FS_SRC" && die "output directory is on the source device"
fi

exec > >(tee -a "$LOG") 2>&1   # log next to the image
echo "== acquire.sh $(date -u +%FT%TZ) dev=$DEV out=$OUT e01=$E01 =="

# --- read-only first ---
PREV_RO=$(blockdev --getro "$DEV") && [[ "$PREV_RO" =~ ^[01]$ ]] || { echo "FAILED: cannot read RO state of $DEV"; exit 3; }
# restore the previous RO state on every exit path; a device that was already RO is never touched; keeps the exit status
restore_ro() { [ "$PREV_RO" = "0" ] && blockdev --setrw "$DEV" && echo "Device RO state restored (rw)."; return 0; }
trap restore_ro EXIT
trap 'exit 130' INT TERM HUP
blockdev --setro "$DEV"
[ "$(blockdev --getro "$DEV")" = "1" ] || { echo "FAILED: device is not read-only"; exit 3; }
echo "Device set read-only (was RO=$PREV_RO)."

fail() { echo "FAILED: $*"; echo "Partial output kept for inspection (not chmod'ed): $OUT"; exit 3; }
trap 'echo "ABORTED (line $LINENO). Partial output, if any, kept: $OUT"' ERR

SRC_SIZE=$(blockdev --getsize64 "$DEV") || fail "cannot read source size"
[[ "$SRC_SIZE" =~ ^[1-9][0-9]*$ ]] || fail "invalid source size: $SRC_SIZE"
SRC_HASH=$(sha256sum -- "$DEV" | cut -d' ' -f1)
echo "Source sha256: $SRC_HASH"

# conv=excl: dd itself refuses a preexisting output file
BLOCK_SIZE=$((4 * 1024 * 1024))
dd if="$DEV" of="$OUT" bs="$BLOCK_SIZE" iflag=fullblock conv=noerror,sync,excl status=progress || fail "dd returned an error"
PADDED_SIZE=$((SRC_SIZE + (BLOCK_SIZE - SRC_SIZE % BLOCK_SIZE) % BLOCK_SIZE))
[ ! -L "$OUT" ] && [ -f "$OUT" ] && [ "$(stat -c %s -- "$OUT")" = "$PADDED_SIZE" ] || fail "unexpected dd output type or size"
if [ "$PADDED_SIZE" != "$SRC_SIZE" ]; then
  truncate --no-create -s "$SRC_SIZE" -- "$OUT" || fail "cannot remove final block padding"
fi
[ "$(stat -c %s -- "$OUT")" = "$SRC_SIZE" ] || fail "image size does not match source"
IMG_HASH=$(sha256sum -- "$OUT" | cut -d' ' -f1)
echo "Image sha256:  $IMG_HASH"
[ "$SRC_HASH" = "$IMG_HASH" ] || fail "hash mismatch (read errors or source changed)"
chmod 0444 -- "$OUT"
echo "RAW image verified and set read-only."

if [ "$E01" -eq 1 ]; then
  ewfacquire -u -t "$OUT_BASE" -f encase6 "$DEV" || fail "ewfacquire returned an error"
  E01_FILE=$OUT_BASE.E01
  ewfverify "$E01_FILE" || fail "ewfverify failed"
  chmod 0444 -- "$OUT_BASE".E[0-9][0-9]* 2>/dev/null || true
  echo "E01 verified: $E01_FILE"
fi
echo "OK sha256=$IMG_HASH"
