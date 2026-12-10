# Timeline report

## Evidence integrity

```
before=46366d69cf7b01b67d319893ca7a5e622364182315bfbec48d2c9c83705d0cac
after=46366d69cf7b01b67d319893ca7a5e622364182315bfbec48d2c9c83705d0cac
result=MATCH
```

## Summary

### compare

| fs | match | coarse | missing |
|---|---:|---:|---:|
| fat32 | 1 | 10 | 4 |

Delete rows only check that a deleted entry exists (presence, not time).

## Detail

| seq | op | path | field | class | delta_ms | recovered | time |
|---|---|---|---|---|---:|---|---|
| 1 | mkdir/file | docs | B | coarse |  |  | 2026-12-09T23:23:06.000000000Z |
| 2 | create/file | a.txt | B | missing |  |  |  |
| 3 | create/file | b_renamed.bin | B | coarse |  |  | 2026-12-09T23:23:13.000000000Z |
| 3 | create/file | b_renamed.bin | M | coarse |  |  | 2026-12-09T23:23:12.000000000Z |
| 4 | modify/file | a.txt | M | missing |  |  |  |
| 5 | access/file | a.txt | A | missing |  |  |  |
| 6 | copy/file | docs/a_copy.txt | B | coarse |  |  | 2026-12-09T23:23:22.000000000Z |
| 6 | copy/file | docs/a_copy.txt | M | coarse |  |  | 2026-12-09T23:23:22.000000000Z |
| 7 | copy_preserve/file | docs/b_keep.bin | B | coarse |  |  | 2026-12-09T23:23:25.000000000Z |
| 7 | copy_preserve/preserved | docs/b_keep.bin | M | coarse |  |  | 2026-12-09T23:23:12.000000000Z |
| 9 | delete/entry_presence | a.txt | M | missing |  | false |  |
| 10 | create/file | c.txt | B | coarse |  |  | 2026-12-09T23:23:34.000000000Z |
| 11 | modify/file | c.txt | M | coarse |  |  | 2026-12-09T23:23:34.000000000Z |
| 12 | delete/entry_presence | docs/b_keep.bin | M | match |  | true | 2026-12-09T23:23:12.000000000Z |
| 12 | delete/parent | docs | M | coarse |  |  | 2026-12-09T23:23:38.000000000Z |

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
