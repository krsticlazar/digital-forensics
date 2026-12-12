# TSK limitations and compensation

Evidence base: The Sleuth Kit 4.15.0 (`fls`, `istat`, `fsstat`, `mmls`) on the three synthetic lab images (FAT32, exFAT, NTFS), the fixtures in `tests/fixtures/<fs>/` (`body.txt`, `istat-*.txt`, `groundtruth.csv`), Linux-driver `stat` values from `scripts/crosscheck.sh` (`tests/fixtures/evidence/crosscheck-*.txt`), and a read-only raw dump of the on-disk directory entries of the FAT32 and exFAT lab images, image hashes unchanged (`tests/fixtures/evidence/fat32-direntries.txt`, `exfat-direntries.txt`). Claims without a file in the repo are marked "lab note (not reproducible from the repo)". All TSK calls use `TZ=UTC`. Ground-truth (GT) times are the scenario log with nanosecond stamps.

Sources: TSK source (`tsk/fs/exfatfs_meta.cpp`, `fatxxfs_meta.cpp`, `fatfs_meta.cpp`, `fatfs_utils.c`, `fs_name.cpp`, branch `develop-2025`, https://github.com/sleuthkit/sleuthkit/tree/develop-2025/tsk/fs); Microsoft exFAT specification (https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification); Linux kernel docs for exFAT and vfat (https://docs.kernel.org/filesystems/exfat.html, https://docs.kernel.org/filesystems/vfat.html). The spec section numbers and the field ranges below were checked against the raw dump, not only against the spec text.

## 1. Does `fls -m` drop sub-second values?

Yes, on every filesystem. The body-file printer writes integer seconds only (`tsk_fs_name_print_mac_md5` formats `PRIu32`; the sub-second formatter `tsk_fs_time_to_str_subsecs` is not called from it).

- NTFS: `istat-66.txt` (`b_renamed.bin`, `$STANDARD_INFORMATION`) has Created `00:54:23.417871400` and File Modified `00:54:23.436596600`; `body.txt` line `66-128-2` has `1796864063` for both (whole second). `istat` keeps 100 ns ticks (7 digits, shown with 9).
- exFAT and FAT: neither `istat` nor `body.txt` has any fraction (see sections 2 and 3). The body file cannot be the source of sub-second values on any filesystem.

Tool compensation / report flag: `timeline` takes sub-second values from `istat`, never from the body file. Keep `body.txt` as the full-coverage source for names, deleted state and whole seconds, and flag a row when body and `istat` disagree on the second.

## 2. Does TSK report FAT create centiseconds?

No. The FAT directory entry holds a create-time tenths byte (`ctimeten`, units of 10 ms, 0-199). Raw dump of the lab FAT32 image (`tests/fixtures/evidence/fat32-direntries.txt`):

| Entry | On-disk create | `ctimeten` | `istat` Created | GT create start |
| --- | --- | --- | --- | --- |
| `C.TXT` | 23:23:34 | 85 | 23:23:34 (`istat-6`) | 23:23:34.856 |
| `b.bin` (deleted) | 23:23:12 | 116 | 23:23:13 (`istat-8`) | 23:23:13.163 |
| `b_keep.bin` (deleted) | 23:23:24 | 154 | 23:23:25 (body) | 23:23:25.543 |

The Linux vfat driver shows the true value: `stat %w` of `/c.txt` is `23:23:34.85` (`tests/fixtures/evidence/crosscheck-fat32.txt`).

TSK source (`fatxxfs_dinode_copy`): `crtime = fatfs_dos_2_unix_time(cdate, ctime, ctimeten)` and `crtime_nano = fatfs_dos_2_nanosec(ctimeten)`. So TSK reads the byte and stores the nanoseconds in `TSK_FS_META`, but:
- the whole-second part of `ctimeten` (values >= 100) is added to the seconds, which is why `b.bin` shows `13` although the DOS time field says `12` (create seconds can be odd, not only even);
- the 10 ms part is dropped by `fatfs_istat` (`tsk_fs_time_to_str`, no `nano`) and by the body printer.

FAT modify time has no tenths field: it is a 2 s DOS time, floored to an even second (`c.txt` modify happened at 35.96-36.01 s, stored and shown as `23:23:34`, error up to 2 s). FAT access time is a date only (`Accessed: 2026-12-09 00:00:00`).

Tool compensation / report flag: record FAT create as whole seconds (1 s, not 2 s, as shown above), modify as 2 s, access as 1 day. Do not claim 10 ms for FAT create even though the disk has it. The planned note "10 ms if TSK proves centiseconds" resolves to no: FAT32 B resolution is 1 s per this evidence; the 10 ms on disk stays hidden by TSK. Flag in the report that the Linux driver shows centiseconds that TSK hides, so a mounted-view cross-check differs from TSK by up to 1 s on create.

## 3. Does TSK apply or expose the exFAT UTC offset and 10 ms fields?

Partly applies the 10 ms field, does not expose either.

Raw dump of the lab exFAT image (labelled, the image behind `tests/fixtures/exfat`), file directory entries (`tests/fixtures/evidence/exfat-direntries.txt`):

| Entry | Create (DOS + 10 ms byte) | Modify (DOS + 10 ms byte) | Access (DOS) | UTC offset bytes |
| --- | --- | --- | --- | --- |
| `c.txt` | 02:26:54 + 139 x 10 ms = 55.39 | 02:26:56 + 47 x 10 ms = 56.47 | 02:26:54 | `0x80` x 3 |
| `b_renamed.bin` | 02:26:32 + 180 = 33.80 | 02:26:32 + 180 = 33.80 | 02:26:46 | `0x80` x 3 |
| `docs` | 02:26:26 + 86 = 27.86 | 02:26:58 + 154 = 59.54 | 02:26:58 | `0x80` x 3 |
| `b_keep.bin` (deleted) | 02:26:46 + 13 = 46.13 | 02:26:32 + 180 = 33.80 | 02:26:32 | `0x80` x 3 |

The raw values agree with the GT to 10 ms (`c.txt` create GT 55.398, modify GT 56.474; `b.bin` create GT 33.807). `0x80` means "offset valid, UTC+0 (0 x 15 min)".

What TSK shows (`istat-522`, `istat-525`, `istat-646`, `body.txt`): `c.txt` Created `02:26:55`, Written `02:26:56`, Accessed `02:26:54`; `b_renamed.bin` Created and Written `02:26:33`. No fraction and no offset anywhere in `istat`, `fls -m`, `fls -l`, `mactime`.

TSK source (`exfatfs_copy_file_inode`): `mtime`/`crtime` get the whole seconds of the 10 ms byte added (`fatfs_dos_2_unix_time(..., tenths)`), and `mtime_nano`/`crtime_nano` are set from it (`fatfs_dos_2_nanosec`). The UTC offset fields are not read at all. `atime_nano` is 0. The nanoseconds live in the library structure but no 4.15 command-line tool prints them (`istat -h` lists no option for it).

Consequences:
- The 10 ms value (`.39`, `.47`, `.80`) is lost; shown seconds are the floor of the true time (`b_renamed.bin` true 33.80 shows 33).
- exFAT access time has no 10 ms field and 2 s resolution, and TSK adds no increment to it, so the shown access time can precede the create time (`c.txt`: Accessed `:54`, Created `:55`). This is not a tool error.
- FAT/exFAT times are local time by definition. TSK interprets the wall-clock value in the process time zone: the same exFAT image gives `fls -m` mtime `1796869616` under `TZ=UTC` and `1796866016` under `TZ=Europe/Belgrade` (3600 s apart, `tests/fixtures/evidence/exfat-tz-compare.txt`), and `istat` prints the same wall clock with the label `(CET)` (lab note, not reproducible from the repo). NTFS is true UTC and converts correctly. The on-disk offset (`0x80`, UTC+0) is ignored. `TZ=UTC` is correct for the lab images only because the disk offset is 0; an image written with a non-zero offset would be shifted wrongly and TSK gives no warning.

Decision (owner, 2026-12-10): option B, report the gap. No raw reader is implemented. Options considered:

| Option | Pros | Cons |
| --- | --- | --- |
| A. Raw directory-entry reader for exFAT (read the file entry set at the byte offset of the entry, decode create/modify 10 ms bytes and the three offset bytes) | Gives the real 10 ms precision and the offset; the raw dump above shows it is about 40 lines and matches GT to 10 ms; no new dependency | Goes beyond "no new filesystem drivers"; must map TSK inode number to image byte offset (directory cluster chain, deleted entries and slot reuse make it hard); a second code path to test and defend in a forensic report |
| B. Report the gap | No new parsing; the report states "exFAT 1 s as shown by TSK 4.15, 10 ms and UTC offset present on disk but not exposed"; ground-truth classes can use a 1 s interval for exFAT B/M | The headline requirement (exFAT 10 ms and offset preserved) is not met; compare classes become coarser; the offset cannot be verified at all |
| C. Bind libtsk (read `crtime_nano`/`mtime_nano` through the library) | Uses TSK's own interpretation | Adds a C library dependency and unsafe FFI; the UTC offset is still unavailable; larger change than A |
| D. Read values from a mounted Linux view | Shows `.89` style values with `stat` | Needs root and a mount; forensically weaker; kernel exFAT behaviour differs from TSK; not usable offline |

Tool compensation / report flag: every exFAT B/M row has `resolution_ns` 1 s (A stays 2 s), and `utc_offset_min` is empty (unknown) for every FAT32 and exFAT event, even though `istat` prints `(UTC)`: that label is the TSK process zone, not the on-disk offset. The report states that the 10 ms values and the UTC offset exist on disk but TSK 4.15 does not expose them.

## 4. FAT deleted names

Two different name sources are visible:
- `fls`/body.txt: deleted `/b.bin (deleted)` (inode 8), `/docs/b_keep.bin (deleted)` (inode 24) show the full name, because the lab driver wrote VFAT long-name entries (`shortname=mixed`) and TSK recovers the long name when the checksum matches.
- `istat` `Name:` is the 8.3 short name with the lost first character replaced by `_`: `_.BIN` (`istat-8`), `__KEEP.BIN` (`istat-24`; the original `B_KEEP.BIN` has first byte `0xE5`). Live entries show `B_RENA~1.BIN` (`istat-10`), `A_COPY.TXT`, `C.TXT`. TSK code substitutes `_` for the `0xE5` marker (`fatxxfs_dent_parse_buf`, `fatxxfs_dinode_copy`).

A deleted file with no long-name entry would appear as `_ame.ext` in the body file too. exFAT keeps the full name when deleted (`b_keep.bin`, istat 646), so only FAT loses the first character.

Tool compensation / report flag: match body rows to `istat` by inode number, never by name. Do not use the `istat` name for display; use the body name.

## 5. NTFS `$STANDARD_INFORMATION` versus `$FILE_NAME` after a rename

`b.bin` was renamed to `b_renamed.bin` (MFT entry 66, `istat-66.txt`; GT rename 00:54:39.05-.19):

| Attribute | Created | File Modified | MFT Modified | Accessed |
| --- | --- | --- | --- | --- |
| `$STANDARD_INFORMATION` | 23.417871400 | 23.436596600 | **39.056437000** | 23.417871400 |
| `$FILE_NAME` (`b_renamed.bin`, attr 48-4) | 23.417871400 | 23.436596600 | 23.436596600 | 23.417871400 |

(All times `2026-12-10 00:54:`.) The rename shows up only in the `$SI` MFT Modified value (39.056, inside the GT window). The `$FN` attribute was not refreshed by the ntfs-3g rename and still carries the creation-time values, including the old `$FN` MFT Modified. `body.txt` line `66-128-2` has `$SI` ctime `1796864079` (00:54:39) and line `66-48-4` has all four `$FN` values `1796864063`. The same stale `$FN` is visible for modifications: `a.txt` (MFT 65) `$FN` all `20.336084200`, `$FN` actual size 0, while `$SI` modified `26.537932100` and the file is 15 bytes; `c.txt` (MFT 72) `$FN` all `45.285957500`, `$SI` modified `46.376564900`.

Tool compensation / report flag: keep both attributes as separate rows (`attr` = SI or FN) and never merge them. `$SI` is the one that records user-visible activity (rename, modify). On ntfs-3g images `$FN` equals creation time and is not a rename indicator; on Windows-written volumes `$FN` is updated differently, so a difference `$SI` vs `$FN` is not by itself evidence of timestomping.

## 6. Linux drivers versus Windows behaviour

Seen in the lab crosscheck (mount `ro,noatime`, UTC options; outputs in `tests/fixtures/evidence/crosscheck-{fat32,exfat,ntfs}.txt`, columns `path|birth|modify|access`):

- vfat: `stat %x` is date only (`2026-12-09 00:00:00`), as on disk. `%w` carries centiseconds (`.85`). `tz=UTC` is required, otherwise local-time stamps are converted with the host zone. The mounted view omits deleted entries and the `$MBR`/`$FAT` pseudo files.
- exFAT: the Linux driver shows 10 ms on create (`/c.txt` `%w` `.89`) and treats access time as 2 s (`%x` `...32.000`, earlier than `%w` `...32.89`). The kernel `time_offset` mount option is used only when a timestamp has no valid offset (docs.kernel.org, default 0); lab images all have a valid UTC+0 offset byte, so `time_offset=0` changes nothing. The crosscheck exFAT image is a different run from the fixture image (absolute times differ by about 2 h), so only the properties above, not the absolute values, were compared.
- ntfs-3g: `stat %w` prints `-` (no birth time through this mount), `%y`/`%x` show 100 ns fractions that agree with `istat` (`b_renamed.bin` M `23.436596600`, A `23.417871400`). Birth time must come from TSK.
- Access time: all lab mounts use `strictatime` (relatime would update atime only when it is older than mtime/ctime) and the crosscheck uses `noatime` so reading does not disturb access times. Windows differs: NTFS last-access updates may be disabled (default on current Windows versions) and delayed up to one hour, FAT access is date only. Do not compare atime between Linux-created lab images and real Windows images without that caveat.
- Where deleted entries are dropped: the mounted view lists live files only. TSK is the only source for deleted rows.

Tool compensation / report flag: the crosscheck compares live files only, create on FAT/exFAT differs by the sub-second part TSK hides, and NTFS birth cannot be cross-checked.

## 7. Other quirks

- Lab note (not reproducible from the repo; the images stay on the lab machine): `fsstat` hangs on some exFAT images. On the lab images `fsstat` exits 0 on FAT32 and on the labelled exFAT, and spins at 100% CPU until killed (`timeout 10` returns 124) on the exFAT image without a volume-label entry. `fls -m` and `istat` work normally on the no-label image, and `fsstat -f exfat` also printed nothing within 10 s there, so forcing the type does not avoid the hang. Workaround: run every TSK call except `fls -r` with a timeout (`dftimeline` uses 120 s; `fls -r` time grows with the image, and it did not hang here), and detect the filesystem type another way than `fsstat` (for example the boot-sector signature `EXFAT   ` at byte 3).
- `mmls` on an unpartitioned (filesystem-only) image prints nothing and exits 1 in TSK 4.15 (confirmed on all three lab images). The runner treats exit 1 with empty stderr as "no partition table, offset 0". The `mmls.txt` fixtures record this.
- `(deleted-realloc)`: exFAT lists `/$OrphanFiles/$VOLUME_GUID (deleted-realloc)` with inode 516, the same inode as the live `/$VOLUME_GUID`. TSK prints it when the name entry is unallocated but the inode is allocated (`fs_name.cpp`). It is a duplicate name for a live inode, not a deleted file. On NTFS the tag follows ` ($FILE_NAME)` (`name ($FILE_NAME) (deleted-realloc)`); the parser keeps the tag in the path, deleted=false, and still labels the row `$FILE_NAME`. This NTFS form is covered by a synthetic body line only, not by a lab image.
- Slot reuse: the deleted `/a.txt` directory entry (FAT inode 6, exFAT entry 522) was reused by `c.txt` created three seconds later. TSK shows only `c.txt`; the deleted `a.txt` row cannot exist. GT rows for `a.txt` are therefore `missing` on FAT32 and exFAT; this is expected, not a tool fault. The same reuse hides the exact delete time (FAT and exFAT keep no deletion time).
- NTFS: `a.txt` (MFT 65, sequence 2) and `docs/b_keep.bin` (MFT 68) remain as deleted entries with both `$SI` and `$FN`, because NTFS does not reuse the slot at once. Orphan entries 16-23 have no `$FILE_NAME`.
- NTFS DOS names: files with long names on Windows-written volumes have a second `$FILE_NAME` (DOS 8.3). `fls` hides DOS names that have a Win32 twin, and `timeline` drops `istat`-only rows with no body line. The lab ntfs-3g image has one `$FILE_NAME` per entry (POSIX namespace), so no DOS name occurs in the fixtures and the drop is untested on real Windows data.
- NTFS `$MFT` (`istat-0`) shows `$SI` times `0000-00-00 00:00:00`, the body line has `0`, and only `$FN` has real times. Treat `0` as "not set".
- Non-UTF8 names: `fls` output is decoded with `from_utf8_lossy`, so such names are altered in `body.txt`.
- TSK without `-z`/`TZ=UTC` prints FAT/exFAT wall-clock values labelled with the host zone (see section 3).

## 8. Confirmed precision versus the planned table

Planned precision table: FAT32 B 1 s (10 ms on disk, hidden by TSK), M 2 s, A 1 day; exFAT B/M 1 s (10 ms and UTC offset on disk, hidden by TSK), A 2 s; NTFS 100 ns for all four. "Confirmed" is what TSK 4.15 shows (`istat`, body). "On disk" is what the raw bytes or the Linux driver show.

| Field | Filesystem | Planned | Confirmed (TSK output) | On disk / other source | Differs? |
| --- | --- | --- | --- | --- | --- |
| B (create) | FAT32 | 1 s | 1 s (floor; odd seconds appear) | 10 ms (`ctimeten`, Linux `%w` .85) | Yes: 10 ms not exposed by TSK |
| M (write) | FAT32 | 2 s | 2 s (even second, floor) | 2 s | No |
| A (access) | FAT32 | 1 day | 1 day (`00:00:00`) | 1 day | No |
| C (change) | FAT32 | n/a | n/a (body ctime 0) | n/a | No |
| B (create) | exFAT | 1 s | 1 s (floor) | 10 ms in the 10 ms byte | Yes: 10 ms not exposed by TSK |
| M (modify) | exFAT | 1 s | 1 s (floor) | 10 ms in the 10 ms byte | Yes: 10 ms not exposed by TSK |
| A (access) | exFAT | 2 s | 2 s (even second, no increment added, can precede B) | 2 s, no 10 ms field | No (note the ordering effect) |
| UTC offset | exFAT | unknown (empty column) | not shown, zone taken from TSK host time zone | `0x80` per field (valid, UTC+0) | Yes: not exposed, option B (section 3) |
| C (change) | exFAT | n/a | n/a | n/a | No |
| B, M, A, C (`$SI`) | NTFS | 100 ns | 100 ns in `istat`, 1 s in body | 100 ns (ntfs-3g `%y`/`%x` agree) | No for `istat`; the body-only value is 1 s |
| `$FN` B, M, A, C | NTFS | 100 ns | 100 ns in `istat` | same; not updated on rename | No (semantics: stale after rename, see section 5) |

Every "Yes" row needs a report flag and a note in `report.md`; the precision table in the report must show the confirmed column, not the planned column.

## 9. E01 input on this Kali (TSK 4.15.0, libewf 20140816)

On the Kali test machine (sleuthkit 4.15.0+dfsg-0kali1 linked against libewf2 20140816-2 and libbfio1 20170123-6; ewf-tools 20140816-2), `fls`, `fsstat` and `mmls` segfault (exit 139) on an `.E01` file, although `fls -i list` offers `ewf`. The crash reproduced on E01 images of both a real FAT32 and a real NTFS USB partition, so it is a library mismatch on this machine and not a property of the images. A synthetic reproduction (4 MiB `mkfs.vfat` image, `ewfacquire`, `fls`/`fsstat`/`mmls` exit 139, `ewfexport` raw sha256 equal to the source, package versions) is committed as `tests/fixtures/evidence/e01-segfault.txt`; the real-media runs are lab notes (observed 2026-12-10 on Kali) and are not reproducible from the repository. `dftimeline` reports such a crash as a TSK tool killed by a signal. TSK on the raw image of the same media works, so `dftimeline timeline` cannot read the E01 directly here.

Acquisition is unaffected: `acquire.sh --e01` (`ewfacquire`) and `ewfverify` work, and `ewfverify` reports SUCCESS on both E01 files.

Workaround used: expose the E01 as raw and run the tool on that view. `ewfmount <file>.E01 <mountpoint>` (without `-X allow_other`, which asserts in `fuse_opt.c`) provides `<mountpoint>/ewf1`; `ewfexport -u -f raw -t <dir>/export <file>.E01` writes `<dir>/export.raw`. The timelines were run on the `ewfexport` output (the `ewf1` view was only listed, not used). For both media the raw export has the same sha256 as the dd image taken from the device, and `dftimeline timeline` on it produced a `timeline.csv` identical to the one from the dd image (`diff` shows no difference) with `hash.txt` MATCH.

Practical rule: the tool's `timeline` command should be given the raw image or the raw view of an E01, not the `.E01` itself, on a machine with this library combination. A newer libewf has not been tried.
