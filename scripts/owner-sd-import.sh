#!/usr/bin/env bash
# Import the SD card from the Windows session 4.4: identity gate, read-only acquire, timeline, compare, diff.
# Usage (from anywhere): bash scripts/owner-sd-import.sh        (env DFT_GT=<file> overrides the ground-truth path)
set -uo pipefail
export TZ=UTC LC_ALL=C

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[[ $EUID != 0 ]] || { printf 'ERROR: do not run as root; the script calls sudo itself\n' >&2; exit 1; }
ts=$(date -u +%Y%m%dT%H%M%SZ)
mkdir -p "$HOME/df-logs"
log="$HOME/df-logs/owner-sd-import-$ts.log"
nis="$HOME/df-evidence/real/nis"
gt=${DFT_GT:-$nis/gt.csv}
by_id=/dev/disk/by-id/mmc-USD_0x00000bbd
serial=0x00000bbd
dft="$root/target/debug/dftimeline"

main() {
    local dev name target out_dir kali_tl rc=0 note=
    fail() { printf 'SD-IMPORT: FAIL (%s)\n' "$1"; exit 1; }
    mmc_errors() { sudo dmesg | grep -iE 'mmc|sdhci|adma' | grep -ciE 'timeout|error|adma|=====|reset'; }

    # ground truth first: nothing touches the card if it is missing
    if [[ ! -f $gt ]]; then
        cat <<EOF
Ground truth not found: $gt
Create the directory and copy the file from Windows (USB stick, or from Windows PowerShell in the folder with gt.csv):
  mkdir -p "$nis"
  scp gt.csv kali-ts:df-evidence/real/nis/gt.csv
Then run again:  bash scripts/owner-sd-import.sh
EOF
        fail "gt.csv missing"
    fi
    [[ $(head -n 1 "$gt" | tr -d '\r') == 'seq,op,path,dest,t_start_utc,t_end_utc' ]] || fail "wrong header in $gt (expected seq,op,path,dest,t_start_utc,t_end_utc)"
    printf 'Ground truth: %s\n' "$gt"

    # --- SD identity gate (read-only use only) ---
    [[ -L $by_id ]] || fail "SD card not found ($by_id); insert it and check: ls -l /dev/disk/by-id | grep mmc"
    dev=$(readlink -f "$by_id"); name=${dev##*/}
    [[ $name =~ ^mmcblk[0-9]+$ && -b $dev ]] || fail "$by_id resolves to $dev, not an mmcblk disk"
    [[ $(cat "/sys/block/$name/device/serial" 2>/dev/null) == "$serial" ]] || fail "serial of $dev is not $serial"
    [[ $(cat "/sys/block/$name/device/type" 2>/dev/null) == SD ]] || fail "sysfs type of $dev is not SD"
    [[ $(lsblk -dn -o TYPE,TRAN "$dev" | tr -s ' ') == 'disk mmc' ]] || fail "$dev is not TYPE=disk TRAN=mmc"
    local root_src
    root_src=$(findmnt -n -o SOURCE /); root_src=${root_src%%\[*}
    if lsblk -nrp -s -o NAME "$root_src" | grep -Fxq "$dev"; then fail "$dev is in the ancestry of the root filesystem"; fi
    local mps
    mps=$(lsblk -nr -o MOUNTPOINTS "$dev" | tr -s ' \n' '\n\n' | grep -v '^$' || true)
    if [[ -n $mps ]]; then
        printf 'The SD card is mounted (probably auto-mounted by the desktop). Unmount it, then run this script again:\n'
        while IFS= read -r m; do printf '  sudo umount %q\n' "$m"; done <<< "$mps"
        fail "SD card is mounted"
    fi
    if [[ -L $by_id-part1 ]]; then target=$(readlink -f "$by_id-part1"); else target=$dev; fi
    [[ $target == "$dev" || $target == "$dev"p[0-9]* ]] || fail "unexpected partition path $target"
    printf 'SD identity OK: %s (serial %s, type SD, mmc), acquiring %s\n' "$dev" "$serial" "$target"
    lsblk -o NAME,SIZE,SERIAL,MODEL,TRAN,RM,MOUNTPOINT "$dev"

    [[ -x $dft ]] || (cd "$root" && cargo build -q) || fail "dftimeline is not built (run: bash scripts/owner-check.sh)"
    { sudo -n true 2>/dev/null || sudo -v; } || fail "sudo is required"

    # --- acquire (read-only), SD health guard around it ---
    local err_before err_after
    err_before=$(mmc_errors)
    out_dir="$nis/$ts"; mkdir -p "$out_dir"
    # the device path is fed to acquire.sh's retype prompt only after the gate above passed
    printf '%s\n' "$target" | sudo bash "$root/scripts/acquire.sh" "$target" "$out_dir/sd-win.dd" || fail "acquire.sh failed (see above)"
    err_after=$(mmc_errors)
    (( err_after <= err_before )) || { sudo dmesg | grep -iE 'mmc|sdhci|adma' | tail -n 8; fail "new SDHCI/ADMA/mmc errors in dmesg ($err_before -> $err_after); do not reuse this image"; }

    # --- analysis ---
    "$dft" timeline "$out_dir/sd-win.dd" --out "$out_dir/tl" || rc=$?
    # 1 = hash changed (the grep below names it); 3 with both outputs = some istat calls failed
    case $rc in
        0|1) ;;
        3) [[ -f $out_dir/tl/timeline.csv && -f $out_dir/tl/hash.txt ]] || fail "dftimeline timeline failed (exit 3)"
           note=' (with istat warnings, sub-second values may be missing)'
           printf 'WARNING: some istat calls failed (see above); continuing with the written timeline\n' ;;
        *) fail "dftimeline timeline failed (exit $rc)" ;;
    esac
    grep -qx 'result=MATCH' "$out_dir/tl/hash.txt" || fail "image hash is not MATCH ($out_dir/tl/hash.txt)"
    "$dft" compare "$out_dir/tl/timeline.csv" "$gt" --out "$out_dir/cmp" || fail "dftimeline compare failed"
    printf 'Compare classes: '
    awk -F, 'NR > 1 && $2 == "compare" {c[$7]++} END {printf "match=%d coarse=%d differs=%d missing=%d\n", c["match"], c["coarse"], c["differs"], c["missing"]}' "$out_dir/cmp/report.csv"
    kali_tl=$(ls -d "$HOME"/df-evidence/real/phase5-sd/*/tl-dd/timeline.csv 2>/dev/null | tail -n 1)
    if [[ -n $kali_tl ]]; then
        "$dft" diff "$kali_tl" "$out_dir/tl/timeline.csv" --out "$out_dir/diff-kali-vs-windows" || fail "dftimeline diff failed"
        printf 'Diff (Kali-made exFAT vs Windows-made): %s/diff-kali-vs-windows/report.md\n' "$out_dir"
    else
        printf 'No Kali-made SD timeline in ~/df-evidence/real/phase5-sd/*/tl-dd; diff skipped.\n'
    fi
    cat <<EOF
Reports:   $out_dir/cmp/report.md  (and report.csv)
Timeline:  $out_dir/tl/timeline.csv
Reminder:  for FAT/exFAT the GT must use the LOCAL wall-clock column (local_start,local_end), for NTFS the UTC one.
           Check the first file: in $out_dir/tl/timeline.csv the B and M times of /a.txt must fall inside
           the local_* window of gt-log.csv. If they match utc_* instead, rebuild gt.csv from the utc_* columns and re-run compare.
Log:       $log
SD-IMPORT: PASS$note
EOF
}

main 2>&1 | tee "$log"
exit "${PIPESTATUS[0]}"
