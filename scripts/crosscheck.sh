#!/usr/bin/env bash
set -euo pipefail
export TZ=UTC
export LC_ALL=C

usage() {
  printf 'Usage: sudo %s <IMAGE> [OUT_FILE]\n' "${0##*/}" >&2
  exit 2
}

[[ $# == 1 || $# == 2 ]] || usage
[[ $EUID == 0 ]] || { printf 'ERROR: run as root (sudo)\n' >&2; exit 1; }
for tool in realpath losetup blkid mount umount findmnt sha256sum stat find sed sort mktemp cp cut; do
  command -v "$tool" >/dev/null || { printf 'ERROR: %s is required\n' "$tool" >&2; exit 1; }
done

image=$(realpath -e -- "$1") || { printf 'ERROR: cannot resolve IMAGE\n' >&2; exit 1; }
[[ $image != /dev && $image != /dev/* ]] || { printf 'ERROR: IMAGE must be outside /dev\n' >&2; exit 1; }
[[ -f $image ]] || { printf 'ERROR: IMAGE must be a regular file\n' >&2; exit 1; }

out_file=${2:-}
out_path=
out_created=0
if [[ -n $out_file ]]; then
  [[ ! -L $out_file && ! -e $out_file ]] || { printf 'ERROR: OUT_FILE must not exist or be a symlink: %s\n' "$out_file" >&2; exit 1; }
  out_dir=$(realpath -e -- "$(dirname -- "$out_file")") || { printf 'ERROR: OUT_FILE directory does not exist\n' >&2; exit 1; }
  out_path="$out_dir/${out_file##*/}"
  [[ $out_path != /dev && $out_path != /dev/* ]] || { printf 'ERROR: OUT_FILE must be outside /dev\n' >&2; exit 1; }
  set -o noclobber
  exec >"$out_path"
  out_created=1
fi

sha_of() { sha256sum -- "$1" | cut -d' ' -f1; }

sha_before=$(sha_of "$image")
printf '# image=%s sha256_before=%s\n' "$image" "$sha_before"

work=$(mktemp -d)
loop=
loop_owned=0
mnt="$work/mnt"
mounted=0
cleanup() {
  local status=$?
  trap - EXIT
  if (( mounted )); then umount -- "$mnt" || status=1; fi
  if (( loop_owned )); then losetup -d -- "$loop" || status=1; fi
  rm -rf -- "$work"
  # only a file this run created (noclobber guaranteed it did not exist); a failed run leaves no partial output
  if (( status != 0 && out_created )); then rm -f -- "$out_path"; fi
  exit "$status"
}
trap cleanup EXIT

copy="$work/image.raw"
cp -- "$image" "$copy"
loop=$(losetup -r --find --show -- "$copy")
loop_owned=1
[[ $(losetup -n -O BACK-FILE -- "$loop") == "$copy" ]] || {
  printf 'ERROR: loop device does not map to the working copy; refusing to mount it\n' >&2
  exit 1
}

fstype=$(blkid -o value -s TYPE -- "$loop" || true)
mkdir -- "$mnt"
case $fstype in
  '') printf 'ERROR: no filesystem found; partitioned images are unsupported (use an unpartitioned filesystem image)\n' >&2; exit 1 ;;
  vfat) mount -t vfat -o ro,noatime,tz=UTC "$loop" "$mnt" ;;
  exfat) mount -t exfat -o ro,noatime,time_offset=0 "$loop" "$mnt" ;;
  ntfs)
    if command -v ntfs-3g >/dev/null; then
      ntfs-3g -o ro,noatime "$loop" "$mnt"
    else
      mount -t ntfs3 -o ro,noatime "$loop" "$mnt"
    fi
    ;;
  *) printf 'ERROR: unsupported filesystem type: %s\n' "$fstype" >&2; exit 1 ;;
esac
mounted=1
mount_options=$(findmnt -n -o OPTIONS --target "$mnt")
[[ ,$mount_options, == *,ro,* ]] || { printf 'ERROR: working copy mounted read-write; refusing to continue\n' >&2; exit 1; }
printf '# mount=%s type=%s options=%s\n' "$loop" "$fstype" "$mount_options"

(cd -- "$mnt" && find . -mindepth 1 -exec stat -c '%n|%w|%y|%x' {} +) | sed 's|^\.||' | sort

sha_after=$(sha_of "$image")
printf '# image=%s sha256_after=%s\n' "$image" "$sha_after"
[[ $sha_after == "$sha_before" ]] || { printf 'ERROR: IMAGE changed during crosscheck\n' >&2; exit 1; }
