#!/usr/bin/env bash
set -euo pipefail
export TZ=UTC

usage() {
  printf 'Usage: %s <MOUNT_DIR> <GT_CSV>\n' "${0##*/}" >&2
  exit 2
}

[[ $# == 2 ]] || usage
command -v mountpoint >/dev/null && command -v findmnt >/dev/null || { printf 'ERROR: mountpoint and findmnt are required\n' >&2; exit 1; }

mount_dir=$(realpath -e -- "$1") || { printf 'ERROR: mount directory does not exist\n' >&2; exit 1; }
[[ -d $mount_dir && ! -L $1 ]] || { printf 'ERROR: MOUNT_DIR must be an existing, non-symlink directory\n' >&2; exit 1; }
mountpoint -q -- "$mount_dir" || { printf 'ERROR: MOUNT_DIR is not a mount point\n' >&2; exit 1; }

source_dev=$(findmnt -n -o SOURCE --target "$mount_dir") || { printf 'ERROR: cannot identify mount source\n' >&2; exit 1; }
source_dev=${source_dev%%\[*}
source_dev=$(readlink -f -- "$source_dev") || { printf 'ERROR: cannot resolve mount source\n' >&2; exit 1; }
[[ -b $source_dev ]] || { printf 'ERROR: mount source is not a block device or loop device\n' >&2; exit 1; }

if [[ $source_dev =~ ^/dev/loop[0-9]+$ ]]; then
  : # Synthetic loop images are the default Phase 1 target.
else
  command -v lsblk >/dev/null || { printf 'ERROR: lsblk is required for removable-device checks\n' >&2; exit 1; }
  parent=$(lsblk -n -o PKNAME -- "$source_dev" | head -n1)
  [[ -n $parent ]] || { printf 'ERROR: cannot identify removable parent device\n' >&2; exit 1; }
  parent_dev=$(readlink -f -- "/dev/$parent")
  removable=$(lsblk -d -n -o RM -- "$parent_dev")
  device_type=$(cat "/sys/block/$parent/device/type" 2>/dev/null || true)
  [[ $removable == 1 || $device_type == SD ]] || { printf 'ERROR: mount source is not on a removable device\n' >&2; exit 1; }
  root_source=$(findmnt -n -o SOURCE --target /)
  root_source=${root_source%%\[*}
  root_source=$(readlink -f -- "$root_source") || true
  if [[ -n $root_source ]] && lsblk -s -n -o PATH -- "$root_source" | grep -Fxq -- "$parent_dev"; then
    printf 'ERROR: refusing the system disk\n' >&2
    exit 1
  fi
  printf 'Mounted removable source: %s\nType that exact device path to confirm: ' "$source_dev" >&2
  IFS= read -r confirmation
  [[ $confirmation == "$source_dev" ]] || { printf 'ERROR: device confirmation did not match\n' >&2; exit 1; }
fi

gt_parent=$(realpath -e -- "$(dirname -- "$2")") || { printf 'ERROR: GT_CSV parent directory must exist\n' >&2; exit 1; }
gt_file="$gt_parent/$(basename -- "$2")"
[[ $gt_file != "$mount_dir"/* ]] || { printf 'ERROR: GT_CSV must be outside MOUNT_DIR\n' >&2; exit 1; }
[[ ! -e $gt_file && ! -L $gt_file ]] || { printf 'ERROR: GT_CSV already exists; refusing to overwrite\n' >&2; exit 1; }

csv_field() { local s=${1//\"/\"\"}; printf '"%s"' "$s"; }
log_event() {
  local seq=$1 op=$2 path=$3 dest=$4 start=$5 end=$6
  printf '%s,%s,%s,%s,%s,%s\n' "$seq" "$(csv_field "$op")" "$(csv_field "$path")" "$(csv_field "$dest")" "$(csv_field "$start")" "$(csv_field "$end")" >> "$gt_file"
}
run_event() {
  local op=$1 path=$2 dest=$3 start end
  shift 3
  start=$(date -u +%Y-%m-%dT%H:%M:%S.%NZ)
  "$@"
  sync
  end=$(date -u +%Y-%m-%dT%H:%M:%S.%NZ)
  ((seq+=1))
  log_event "$seq" "$op" "$path" "$dest" "$start" "$end"
}

cd -- "$mount_dir"
[[ ! -e docs && ! -L docs && ! -e a.txt && ! -L a.txt && ! -e b.bin && ! -L b.bin && ! -e b_renamed.bin && ! -L b_renamed.bin && ! -e c.txt && ! -L c.txt ]] || { printf 'ERROR: scenario paths already exist; refusing to overwrite\n' >&2; exit 1; }
( set -o noclobber; : > "$gt_file" ) || { printf 'ERROR: cannot create GT_CSV without clobbering\n' >&2; exit 1; }
printf 'seq,op,path,dest,t_start_utc,t_end_utc\n' >> "$gt_file"
seq=0

run_event mkdir docs '' mkdir -- docs; sleep 3
run_event create a.txt '' sh -c 'set -o noclobber; printf "alpha\n" > a.txt'; sleep 3
run_event create b.bin '' sh -c 'set -o noclobber; head -c 1048576 /dev/zero > b.bin'; sleep 3
run_event modify a.txt '' sh -c 'printf "appended\n" >> a.txt'; sleep 3
run_event access a.txt '' cat -- a.txt >/dev/null; sleep 3
run_event copy a.txt docs/a_copy.txt cp -- a.txt docs/a_copy.txt; sleep 3
run_event copy_preserve b.bin docs/b_keep.bin cp -p -- b.bin docs/b_keep.bin; sleep 3
run_event rename b.bin b_renamed.bin mv -- b.bin b_renamed.bin; sleep 3
run_event delete a.txt '' rm -- a.txt; sleep 3
run_event create c.txt '' sh -c 'set -o noclobber; printf "before\n" > c.txt'
sleep 1
run_event modify c.txt '' sh -c 'printf "after\n" >> c.txt'; sleep 3
run_event delete docs/b_keep.bin '' rm -- docs/b_keep.bin
