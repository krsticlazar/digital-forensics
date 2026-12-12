#!/usr/bin/env bash
set -euo pipefail

usage() { echo "Usage: $0 <IMAGE> <OUT_DIR>" >&2; exit 2; }
[[ $# == 2 ]] || usage
image=$(realpath -- "$1")
out=$2
[[ -f $image && -r $image ]] || { echo "ERROR: image is not a readable regular file" >&2; exit 1; }
[[ ! -e $out ]] || { echo "ERROR: output path already exists: $out" >&2; exit 1; }
for tool in realpath mktemp mkdir mv rm sha256sum mmls fsstat fls istat mactime awk sort timeout; do
    command -v "$tool" >/dev/null || { echo "ERROR: required tool missing: $tool" >&2; exit 1; }
done

export TZ=UTC
# literal replacement: paths may contain '|' or sed metacharacters
redact() { local l; while IFS= read -r l || [[ -n $l ]]; do printf '%s\n' "${l//"$image"/<IMAGE>}"; done <"$1"; }
mkdir -p -- "$out"
tmp=$(mktemp -d)
preserve_out=0
cleanup() {
    status=$?
    rm -rf -- "$tmp"
    if (( status != 0 && preserve_out == 0 )); then rm -rf -- "$out"; fi
    exit "$status"
}
trap cleanup EXIT
before=$(sha256sum -- "$image" | awk '{print $1}')
run_fsstat() {
    local status
    if timeout --kill-after=5s 30s fsstat "$@"; then return 0; else status=$?; fi
    if [[ $status == 124 || $status == 137 ]]; then echo "ERROR: fsstat timed out after 30 seconds" >&2; fi
    return "$status"
}

# A partitioned image is read at its single data partition (same row rule as src/tsk.rs).
# mmls rejects a raw filesystem image; fsstat success confirms that it is the
# unpartitioned layout (offset 0) rather than an unreadable image.
offset=0
if mmls "$image" >"$tmp/mmls.txt" 2>&1; then
    # $3+0 drops the leading zeros of mmls sector numbers
    starts=$(awk '$1 ~ /:$/ && $2 != "Meta" && $2 !~ /^-/ && $3 ~ /^[0-9]+$/ { print $3+0 }' "$tmp/mmls.txt")
    [[ $starts =~ ^[0-9]+$ ]] || { echo "ERROR: image must have exactly one data partition" >&2; exit 1; }
    offset=$starts
    mv -- "$tmp/mmls.txt" "$out/mmls.txt"
else
    mmls_status=$?
    if run_fsstat "$image" >"$tmp/fsstat.txt" 2>"$tmp/fsstat.err"; then
        printf 'Expected: unpartitioned raw filesystem image; mmls exit status %s.\n' "$mmls_status" >"$out/mmls.txt"
        printf 'mmls diagnostic (paths redacted):\n' >>"$out/mmls.txt"
        redact "$tmp/mmls.txt" >>"$out/mmls.txt"
    else
        redact "$tmp/mmls.txt" >"$out/mmls.txt"
        redact "$tmp/fsstat.err" >&2
        echo "ERROR: mmls failed and fsstat could not confirm a raw filesystem" >&2
        exit 1
    fi
fi

if [[ ! -s $tmp/fsstat.txt ]]; then
    run_fsstat -o "$offset" "$image" >"$tmp/fsstat.txt" 2>"$tmp/fsstat.err" || {
        redact "$tmp/fsstat.err" >&2
        echo "ERROR: fsstat failed" >&2
        exit 1
    }
fi
mv -- "$tmp/fsstat.txt" "$out/fsstat.txt"
fls -r -m / -o "$offset" "$image" >"$tmp/body.txt" 2>"$tmp/fls.err" || {
    redact "$tmp/fls.err" >&2
    echo "ERROR: fls failed" >&2
    exit 1
}
mv -- "$tmp/body.txt" "$out/body.txt"

# TSK virtual nodes have no backing inode for istat; take fixed fields from the right so names may contain '|'.
awk '{ n=split($0, f, /\|/); i=n-8; m=n-7; if (n >= 11 && f[i] ~ /^[0-9]+(-[0-9]+-[0-9]+)?$/ && f[m] !~ /^[Vv]\//) { split(f[i], a, "-"); print a[1] } }' "$out/body.txt" | sort -nu >"$tmp/inodes.txt"
while IFS= read -r inode; do
    [[ -n $inode ]] || continue
    istat -o "$offset" "$image" "$inode" >"$tmp/istat-$inode.txt" 2>"$tmp/istat.err" || {
        redact "$tmp/istat.err" >&2
        echo "ERROR: istat failed for inode $inode" >&2
        exit 1
    }
    mv -- "$tmp/istat-$inode.txt" "$out/istat-$inode.txt"
done <"$tmp/inodes.txt"
mactime -b "$out/body.txt" -d -z UTC >"$tmp/mactime.txt" 2>"$tmp/mactime.err" || {
    redact "$tmp/mactime.err" >&2
    echo "ERROR: mactime failed" >&2
    exit 1
}
mv -- "$tmp/mactime.txt" "$out/mactime.txt"

after=$(sha256sum -- "$image" | awk '{print $1}')
if [[ $before == "$after" ]]; then result=MATCH; else result=MISMATCH; fi
printf 'before=%s\nafter=%s\nresult=%s\n' "$before" "$after" "$result" >"$out/hash.txt"
if [[ $before != "$after" ]]; then
    preserve_out=1
    echo "ERROR: image hash changed during capture" >&2
    exit 1
fi
