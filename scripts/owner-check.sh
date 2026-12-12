#!/usr/bin/env bash
# One-command re-verification of the whole toolchain on Kali (synthetic images only, no real device is touched).
# Usage (from anywhere): bash scripts/owner-check.sh
set -uo pipefail
export TZ=UTC LC_ALL=C

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[[ $EUID != 0 ]] || { printf 'ERROR: do not run as root; the script calls sudo itself\n' >&2; exit 1; }
ts=$(date -u +%Y%m%dT%H%M%SZ)
log_dir="$HOME/df-logs"
mkdir -p "$log_dir"
log="$log_dir/owner-check-$ts.log"
ev="$HOME/df-evidence/owner-check-$ts"
mkdir -p "$ev"
{ sudo -n true 2>/dev/null || sudo -v; } || { printf 'ERROR: sudo is required\n' >&2; exit 1; }

main() {
    local n=0 failed=0 dft="$root/target/debug/dftimeline" fs

    res() { # STATUS NAME [REASON]
        n=$((n + 1))
        printf 'STEP %d %s ... %s\n' "$n" "$2" "$1"
        [[ -z ${3:-} ]] || printf '    %s\n' "$3"
        [[ $1 != FAIL ]] || failed=$((failed + 1))
    }
    # kept short on purpose: last lines of a step log explain a failure
    tail_of() { tail -n "${2:-8}" "$1" | sed 's/^/    | /'; }
    cleanup() {
        local m l
        trap - EXIT INT TERM
        for m in $(findmnt -rn -o TARGET | grep -F "$ev/"); do sudo umount "$m" 2>/dev/null; done
        for l in $(losetup -nl -O NAME,BACK-FILE | awk -v p="$ev/" 'index($2, p) == 1 {print $1}'); do sudo losetup -d "$l" 2>/dev/null; done
        if (( failed == 0 )); then printf 'OWNER-CHECK: PASS\n'; else printf 'OWNER-CHECK: FAIL (%d failed)\n' "$failed"; fi
        printf 'Log: %s\nEvidence: %s\n' "$log" "$ev"
        (( failed == 0 )) || exit 1
        exit 0
    }
    trap cleanup EXIT
    trap 'exit 130' INT TERM

    # counts "match=1 coarse=10 differs=0 missing=4" from a report.csv (compare rows, class in column 7)
    counts_of() {
        awk -F, 'NR > 1 && $2 == "compare" {c[$7]++} END {printf "match=%d coarse=%d differs=%d missing=%d", c["match"], c["coarse"], c["differs"], c["missing"]}' "$1"
    }
    golden_of() {
        awk -F, 'NR > 1 {c[$1] = $2} END {printf "match=%d coarse=%d differs=%d missing=%d", c["match"], c["coarse"], c["differs"], c["missing"]}' "$1"
    }

    cd "$root" || exit 1

    # 1 git state: never modifies local changes
    local state=PASS why='' dirty behind
    dirty=$(git status --porcelain)
    [[ -z $dirty ]] || { state=WARN; why="uncommitted local changes (left untouched): $(printf '%s' "$dirty" | head -n 5 | tr '\n' ';')"; }
    if git fetch -q 2>/dev/null; then
        behind=$(git rev-list --count 'HEAD..@{u}' 2>/dev/null || echo 0)
        if (( behind > 0 )) && ! git pull --ff-only -q 2>/dev/null; then
            state=WARN; why="$why; behind origin by $behind and git pull --ff-only failed"
        fi
    else
        state=WARN; why="$why; git fetch failed (offline?), checks run on the current tree"
    fi
    res "$state" "git state ($(git rev-parse --short HEAD))" "${why#; }"

    # 2 kali-check (cargo build, cargo test)
    if bash scripts/kali-check.sh > "$ev/kali-check.out" 2>&1; then
        res PASS "kali-check (build, test)"
    else
        res FAIL "kali-check (build, test)" "see $ev/kali-check.out"
        tail_of "$ev/kali-check.out" 12
    fi

    # 3 acquire.sh partition branch, on a loop device over a synthetic image in $ev (cleanup detaches it)
    # 0 pass, 1 fail, 2 skipped because the loop partition cannot be set up
    smoke_acquire() {
        local img=$ev/smoke.img start=2048 count=14336 loop p1 want got
        truncate -s 8M "$img" || return 1
        printf 'label: dos\nstart=%s, size=%s, type=83\n' "$start" "$count" | sfdisk -q "$img" ||
            { printf 'sfdisk failed\n'; return 2; }
        # random content so the hash proves the partition region was read
        dd if=/dev/urandom of="$img" bs=512 seek=$start count=$count conv=notrunc status=none || return 1
        loop=$(sudo losetup -P --find --show "$img") || { printf 'losetup failed\n'; return 2; }
        p1=${loop}p1
        for _ in 1 2 3 4 5 6 7 8 9 10; do [[ -b $p1 ]] && break; sleep 0.5; done
        [[ -b $p1 ]] || { printf '%s did not appear\n' "$p1"; return 2; }
        sudo blockdev --setrw "$p1" || return 1 # new loops default to RO=1; start writable so the restore is observable
        printf '%s\n' "$p1" | sudo bash scripts/acquire.sh "$p1" "$ev/smoke-p1.dd" ||
            { printf 'acquire.sh exited non-zero\n'; return 1; }
        [[ $(sudo blockdev --getro "$p1") == 0 ]] || { printf 'RO state not restored\n'; return 1; }
        want=$(dd if="$img" bs=512 skip=$start count=$count status=none | sha256sum | cut -d' ' -f1) || return 1
        got=$(sudo sha256sum "$ev/smoke-p1.dd" | cut -d' ' -f1) || return 1
        [[ $got == "$want" ]] || { printf 'image=%s expected=%s\n' "$got" "$want"; return 1; }
    }
    local smoke_rc=0
    smoke_acquire > "$ev/smoke.out" 2>&1 || smoke_rc=$?
    case $smoke_rc in
        0) res PASS "acquire partition (loop device, hash match, RO restored)" ;;
        2) res WARN "acquire partition" "skipped: $(tail -n 1 "$ev/smoke.out")" ;;
        *) res FAIL "acquire partition" "see $ev/smoke.out"; tail_of "$ev/smoke.out" ;;
    esac

    # 4 hash vs sha256sum on a fresh synthetic image
    if [[ ! -x $dft ]]; then
        res FAIL "dftimeline hash == sha256sum" "binary missing: $dft"
    else
        head -c 3145728 /dev/urandom > "$ev/hash-synth.img"
        local a b
        a=$("$dft" hash "$ev/hash-synth.img" | cut -d' ' -f1)
        b=$(sha256sum "$ev/hash-synth.img" | cut -d' ' -f1)
        if [[ -n $a && $a == "$b" ]]; then res PASS "dftimeline hash == sha256sum"
        else res FAIL "dftimeline hash == sha256sum" "dftimeline=$a sha256sum=$b"; fi
    fi

    # 5 lab images (sudo, loop devices, new dir only)
    for fs in fat32 exfat ntfs; do
        { sudo -n true 2>/dev/null || sudo -v; }
        if bash scripts/lab-image.sh "$fs" "$ev" > "$ev/lab-$fs.out" 2>&1 && [[ -f $ev/$fs.img && -f $ev/$fs-gt.csv ]]; then
            res PASS "lab-image $fs"
        else
            res FAIL "lab-image $fs" "see $ev/lab-$fs.out"
            tail_of "$ev/lab-$fs.out"
        fi
    done

    # 6 timeline: hash MATCH, image unchanged
    for fs in fat32 exfat ntfs; do
        local img="$ev/$fs.img" sha_a mt_a sha_b mt_b
        if [[ ! -f $img ]]; then res FAIL "timeline $fs" "missing image $img"; continue; fi
        sha_a=$(sha256sum "$img" | cut -d' ' -f1); mt_a=$(stat -c %Y "$img")
        if ! "$dft" timeline "$img" --out "$ev/tl-$fs" > "$ev/tl-$fs.out" 2>&1; then
            res FAIL "timeline $fs" "dftimeline timeline failed"; tail_of "$ev/tl-$fs.out"; continue
        fi
        sha_b=$(sha256sum "$img" | cut -d' ' -f1); mt_b=$(stat -c %Y "$img")
        if ! grep -qx 'result=MATCH' "$ev/tl-$fs/hash.txt" 2>/dev/null; then res FAIL "timeline $fs" "hash.txt is not result=MATCH ($ev/tl-$fs/hash.txt)"
        elif [[ $sha_a != "$sha_b" || $mt_a != "$mt_b" ]]; then res FAIL "timeline $fs" "image sha256 or mtime changed"
        else res PASS "timeline $fs (hash MATCH, image unchanged)"; fi
    done

    # 7 compare against the golden class counts
    for fs in fat32 exfat ntfs; do
        local want got
        if [[ ! -f $ev/tl-$fs/timeline.csv ]]; then res FAIL "compare $fs" "missing timeline.csv"; continue; fi
        if ! "$dft" compare "$ev/tl-$fs/timeline.csv" "$ev/$fs-gt.csv" --out "$ev/cmp-$fs" > "$ev/cmp-$fs.out" 2>&1; then
            res FAIL "compare $fs" "dftimeline compare failed"; tail_of "$ev/cmp-$fs.out"; continue
        fi
        want=$(golden_of "$root/tests/fixtures/$fs/expected_summary.csv")
        got=$(counts_of "$ev/cmp-$fs/report.csv")
        if [[ $want == "$got" ]]; then res PASS "compare $fs ($got)"
        else res FAIL "compare $fs" "got $got, expected $want"; fi
    done

    # 8 diff fat32 vs exfat
    if "$dft" diff "$ev/tl-fat32/timeline.csv" "$ev/tl-exfat/timeline.csv" --out "$ev/diff-fat32-exfat" > "$ev/diff.out" 2>&1 &&
        (( $(wc -l < "$ev/diff-fat32-exfat/diff.csv") > 1 )); then
        res PASS "diff fat32 vs exfat ($(( $(wc -l < "$ev/diff-fat32-exfat/diff.csv") - 1 )) rows)"
    else
        res FAIL "diff fat32 vs exfat" "no diff rows, see $ev/diff.out"
    fi

    # 9 acquire refusals (stdin is empty, so even a passed gate could not confirm a write)
    local rc
    sudo bash scripts/acquire.sh "$ev/fat32.img" "$ev/refuse1.dd" < /dev/null > "$ev/refuse1.out" 2>&1; rc=$?
    if (( rc == 2 )) && grep -q 'REFUSED' "$ev/refuse1.out" && [[ ! -e $ev/refuse1.dd ]]; then res PASS "acquire refuses a regular file"
    else res FAIL "acquire refuses a regular file" "exit=$rc, see $ev/refuse1.out"; fi
    sudo bash scripts/acquire.sh /dev/sda "$ev/refuse2.dd" < /dev/null > "$ev/refuse2.out" 2>&1; rc=$?
    if (( rc != 0 )) && grep -q 'REFUSED' "$ev/refuse2.out" && [[ ! -e $ev/refuse2.dd ]]; then res PASS "acquire refuses /dev/sda"
    else res FAIL "acquire refuses /dev/sda" "exit=$rc, see $ev/refuse2.out"; fi

    # 10 crosscheck on the fat32 image, image unchanged
    local sha_x1 sha_x2 lines
    if [[ -f $ev/fat32.img ]]; then
        sha_x1=$(sha256sum "$ev/fat32.img" | cut -d' ' -f1)
        { sudo -n true 2>/dev/null || sudo -v; }
        sudo bash scripts/crosscheck.sh "$ev/fat32.img" > "$ev/crosscheck-fat32.txt" 2> "$ev/crosscheck-fat32.err"; rc=$?
        sha_x2=$(sha256sum "$ev/fat32.img" | cut -d' ' -f1)
        lines=$(grep -vc '^#' "$ev/crosscheck-fat32.txt")
        if (( rc != 0 )); then res FAIL "crosscheck fat32" "exit=$rc"; tail_of "$ev/crosscheck-fat32.err"
        elif (( lines < 1 )); then res FAIL "crosscheck fat32" "no stat lines in $ev/crosscheck-fat32.txt"
        elif [[ $sha_x1 != "$sha_x2" ]]; then res FAIL "crosscheck fat32" "image sha256 changed"
        else res PASS "crosscheck fat32 ($lines stat lines, image unchanged)"; fi
    else
        res FAIL "crosscheck fat32" "missing image"
    fi
}

main 2>&1 | tee "$log"
exit "${PIPESTATUS[0]}"
