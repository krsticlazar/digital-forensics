# Timeline report

## Evidence integrity

```
before=b53f8d8bf04c65fb074532706ee191b576fce0661140a5664d1a447a8b5f7e54
after=b53f8d8bf04c65fb074532706ee191b576fce0661140a5664d1a447a8b5f7e54
result=MATCH
```

## Summary

### compare

| fs | match | coarse | missing |
|---|---:|---:|---:|
| exfat | 1 | 10 | 4 |

Delete rows only check that a deleted entry exists (presence, not time).

## Detail

| seq | op | path | field | class | delta_ms | recovered | time |
|---|---|---|---|---|---:|---|---|
| 1 | mkdir/file | docs | B | coarse |  |  | 2026-12-10T02:26:26.000000000Z |
| 2 | create/file | a.txt | B | missing |  |  |  |
| 3 | create/file | b_renamed.bin | B | coarse |  |  | 2026-12-10T02:26:33.000000000Z |
| 3 | create/file | b_renamed.bin | M | coarse |  |  | 2026-12-10T02:26:33.000000000Z |
| 4 | modify/file | a.txt | M | missing |  |  |  |
| 5 | access/file | a.txt | A | missing |  |  |  |
| 6 | copy/file | docs/a_copy.txt | B | coarse |  |  | 2026-12-10T02:26:43.000000000Z |
| 6 | copy/file | docs/a_copy.txt | M | coarse |  |  | 2026-12-10T02:26:43.000000000Z |
| 7 | copy_preserve/file | docs/b_keep.bin | B | coarse |  |  | 2026-12-10T02:26:46.000000000Z |
| 7 | copy_preserve/preserved | docs/b_keep.bin | M | coarse |  |  | 2026-12-10T02:26:33.000000000Z |
| 9 | delete/entry_presence | a.txt | M | missing |  | false |  |
| 10 | create/file | c.txt | B | coarse |  |  | 2026-12-10T02:26:55.000000000Z |
| 11 | modify/file | c.txt | M | coarse |  |  | 2026-12-10T02:26:56.000000000Z |
| 12 | delete/entry_presence | docs/b_keep.bin | M | match |  | true | 2026-12-10T02:26:33.000000000Z |
| 12 | delete/parent | docs | M | coarse |  |  | 2026-12-10T02:26:59.000000000Z |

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
