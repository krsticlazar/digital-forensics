#!/usr/bin/env bash
set -euo pipefail
export TZ=UTC

usage() {
  printf 'Usage: %s <fat32|exfat|ntfs> <LAB_DIR>\n' "${0##*/}" >&2
  exit 2
}

[[ $# == 2 ]] || usage
fs=${1,,}
case $fs in fat32|exfat|ntfs) ;; *) usage ;; esac

[[ ! -L $2 ]] || { printf 'ERROR: LAB_DIR must not be a symlink\n' >&2; exit 1; }
lab_dir=$(realpath -m -- "$2") || { printf 'ERROR: cannot resolve LAB_DIR\n' >&2; exit 1; }
[[ $lab_dir != /dev && $lab_dir != /dev/* ]] || { printf 'ERROR: LAB_DIR must be outside /dev\n' >&2; exit 1; }
mkdir -p -- "$lab_dir"
lab_dir=$(realpath -e -- "$lab_dir") || { printf 'ERROR: cannot resolve LAB_DIR\n' >&2; exit 1; }
[[ -d $lab_dir && $lab_dir != /dev && $lab_dir != /dev/* ]] || { printf 'ERROR: LAB_DIR must be a directory outside /dev\n' >&2; exit 1; }

image="$lab_dir/$fs.img"
mount_dir="$lab_dir/$fs-mount"
scenario="$(dirname -- "${BASH_SOURCE[0]}")/scenario.sh"
[[ -f $scenario ]] || { printf 'ERROR: scenario.sh is missing\n' >&2; exit 1; }
[[ ! -e $image && ! -L $image && ! -e $mount_dir && ! -L $mount_dir && ! -e "$image.sha256" && ! -L "$image.sha256" ]] || {
  printf 'ERROR: lab image, mount directory, or hash already exists; refusing to overwrite\n' >&2
  exit 1
}
ground_truth="$lab_dir/$fs-gt.csv"
[[ ! -e $ground_truth && ! -L $ground_truth ]] || {
  printf 'ERROR: ground-truth CSV already exists; refusing to overwrite\n' >&2
  exit 1
}
command -v truncate >/dev/null || { printf 'ERROR: truncate is required\n' >&2; exit 1; }
command -v losetup >/dev/null || { printf 'ERROR: losetup is required\n' >&2; exit 1; }
command -v mountpoint >/dev/null || { printf 'ERROR: mountpoint is required\n' >&2; exit 1; }
command -v sha256sum >/dev/null || { printf 'ERROR: sha256sum is required\n' >&2; exit 1; }
command -v lsblk >/dev/null || { printf 'ERROR: lsblk is required\n' >&2; exit 1; }
command -v blockdev >/dev/null || { printf 'ERROR: blockdev is required\n' >&2; exit 1; }
command -v findmnt >/dev/null || { printf 'ERROR: findmnt is required\n' >&2; exit 1; }

size=256M
[[ $fs != ntfs ]] || size=512M
(
  set -o noclobber
  : > "$image"
)
[[ -f $image && ! -L $image && ! -b $image ]] || { printf 'ERROR: image path is not a fresh regular file\n' >&2; exit 1; }
truncate -s "$size" -- "$image"
loop=
loop_owned=0
mounted=0
cleanup() {
  local status=$?
  trap - EXIT
  if (( mounted )); then sudo -n umount -- "$mount_dir" || status=1; fi
  if (( loop_owned )); then
    if [[ -b $loop && $(lsblk -dn -o TYPE -- "$loop" 2>/dev/null) == loop && $(sudo -n losetup -n -O BACK-FILE -- "$loop" 2>/dev/null) == "$image" ]]; then
      sudo -n losetup -d -- "$loop" || status=1
    else
      printf 'ERROR: loop backing changed; refusing to detach %s\n' "$loop" >&2
      status=1
    fi
  fi
  rmdir -- "$mount_dir" 2>/dev/null || true
  exit "$status"
}
trap cleanup EXIT

case $fs in
  fat32)
    command -v mkfs.vfat >/dev/null || { printf 'ERROR: mkfs.vfat is required\n' >&2; exit 1; }
    sudo -n mkfs.vfat -F 32 "$image"
    ;;
  exfat)
    command -v mkfs.exfat >/dev/null || { printf 'ERROR: mkfs.exfat is required\n' >&2; exit 1; }
    sudo -n mkfs.exfat -L DFLAB "$image"
    ;;
  ntfs)
    command -v mkfs.ntfs >/dev/null || { printf 'ERROR: mkfs.ntfs is required\n' >&2; exit 1; }
    sudo -n mkfs.ntfs -F "$image"
    ;;
esac

loop=$(sudo -n losetup --find --show "$image")
backing=$(sudo -n losetup -n -O BACK-FILE -- "$loop")
[[ -b $loop && $(lsblk -dn -o TYPE -- "$loop") == loop && $backing == "$image" ]] || {
  printf 'ERROR: loop device does not map to the new lab image; refusing to mount it\n' >&2
  exit 1
}
loop_owned=1
loop_ro=$(sudo -n blockdev --getro "$loop")
if [[ $loop_ro == 1 ]]; then
  sudo -n blockdev --setrw "$loop"
  loop_ro=$(sudo -n blockdev --getro "$loop")
fi
[[ $loop_ro == 0 ]] || { printf 'ERROR: verified lab loop is not writable; refusing to mount it\n' >&2; exit 1; }
mkdir -- "$mount_dir"
case $fs in
  fat32) sudo -n mount -t vfat -o "strictatime,tz=UTC,uid=$(id -u),gid=$(id -g)" "$loop" "$mount_dir" ;;
  exfat) sudo -n mount -t exfat -o "strictatime,time_offset=0,uid=$(id -u),gid=$(id -g)" "$loop" "$mount_dir" ;;
  ntfs)
    if command -v ntfs-3g >/dev/null; then
      sudo -n ntfs-3g -o "strictatime,uid=$(id -u),gid=$(id -g)" "$loop" "$mount_dir"
    else
      sudo -n mount -t ntfs3 -o "strictatime,uid=$(id -u),gid=$(id -g)" "$loop" "$mount_dir"
    fi
    ;;
esac
mounted=1
if mount_info=$(findmnt -n -o SOURCE,FSTYPE,OPTIONS --target "$mount_dir"); then
  printf 'Mount: %s\n' "$mount_info"
  mount_options=$(findmnt -n -o OPTIONS --target "$mount_dir")
  [[ ,$mount_options, == *,rw,* ]] || { printf 'ERROR: lab filesystem mounted read-only; refusing to run scenario\n' >&2; exit 1; }
else
  printf 'WARNING: unable to inspect mounted filesystem with findmnt\n' >&2
fi
bash "$scenario" "$mount_dir" "$ground_truth"
sudo -n umount -- "$mount_dir"
mounted=0
sudo -n losetup -d -- "$loop"
loop=
loop_owned=0
chmod 0444 -- "$image"
sha256sum -- "$image" > "$image.sha256"
