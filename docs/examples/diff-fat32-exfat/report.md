# Timeline report

## Evidence integrity

not provided

## Summary

### diff

| fs | changed | only_a |
|---|---:|---:|
| fat32-vs-exfat | 15 | 3 |

## Detail

| seq | op | path | field | class | delta_ms | recovered | time |
|---|---|---|---|---|---:|---|---|
|  |  | /b.bin | B | only_a |  |  | 2026-12-09T23:23:13.000000000Z |
|  |  | /b.bin | M | only_a |  |  | 2026-12-09T23:23:12.000000000Z |
|  |  | /b.bin | A | only_a |  |  | 2026-12-09T00:00:00.000000000Z |
|  |  | /b_renamed.bin | B | changed | 11000000 |  | 2026-12-10T02:26:33.000000000Z |
|  |  | /b_renamed.bin | M | changed | 11001000 |  | 2026-12-10T02:26:33.000000000Z |
|  |  | /b_renamed.bin | A | changed | 95206000 |  | 2026-12-10T02:26:46.000000000Z |
|  |  | /c.txt | B | changed | 11001000 |  | 2026-12-10T02:26:55.000000000Z |
|  |  | /c.txt | M | changed | 11002000 |  | 2026-12-10T02:26:56.000000000Z |
|  |  | /c.txt | A | changed | 95214000 |  | 2026-12-10T02:26:54.000000000Z |
|  |  | /docs | B | changed | 11000000 |  | 2026-12-10T02:26:26.000000000Z |
|  |  | /docs | M | changed | 11001000 |  | 2026-12-10T02:26:59.000000000Z |
|  |  | /docs | A | changed | 95218000 |  | 2026-12-10T02:26:58.000000000Z |
|  |  | /docs/a_copy.txt | B | changed | 11001000 |  | 2026-12-10T02:26:43.000000000Z |
|  |  | /docs/a_copy.txt | M | changed | 11001000 |  | 2026-12-10T02:26:43.000000000Z |
|  |  | /docs/a_copy.txt | A | changed | 95202000 |  | 2026-12-10T02:26:42.000000000Z |
|  |  | /docs/b_keep.bin | B | changed | 11001000 |  | 2026-12-10T02:26:46.000000000Z |
|  |  | /docs/b_keep.bin | M | changed | 11001000 |  | 2026-12-10T02:26:33.000000000Z |
|  |  | /docs/b_keep.bin | A | changed | 95192000 |  | 2026-12-10T02:26:32.000000000Z |

## Resolution table

| fs | B | M | A | UTC offset |
|---|---|---|---|---|
| FAT32 | 1 s | 2 s | 1 day | not stored |
| exFAT | 1 s | 1 s | 2 s | unknown |
| NTFS | 100 ns | 100 ns | 100 ns | UTC |

FAT and exFAT hold finer values on disk (FAT create and exFAT B/M carry 10 ms, exFAT stores a UTC offset), but TSK 4.15 does not expose them.

FAT and exFAT times are printed with Z but assume TZ=UTC: the real UTC offset is unknown.

## Limitations

See docs/tsk-limitations.md in the repository.
