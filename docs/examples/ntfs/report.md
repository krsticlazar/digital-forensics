# Timeline report

## Evidence integrity

```
before=dbfe23501ec9dd2b83d3e2dd03f5d6c8253026d9faffb28ee3e74eecf7817332
after=dbfe23501ec9dd2b83d3e2dd03f5d6c8253026d9faffb28ee3e74eecf7817332
result=MATCH
```

## Summary

### compare

| fs | match |
|---|---:|
| ntfs | 18 |

Delete rows only check that a deleted entry exists (presence, not time).

## Detail

| seq | op | path | field | class | delta_ms | recovered | time |
|---|---|---|---|---|---:|---|---|
| 1 | mkdir/file | docs | B | match |  |  | 2026-12-10T00:54:16.612837200Z |
| 2 | create/file | a.txt | B | match |  |  | 2026-12-10T00:54:20.336084200Z |
| 3 | create/file | b_renamed.bin | B | match |  |  | 2026-12-10T00:54:23.417871400Z |
| 3 | create/file | b_renamed.bin | M | match |  |  | 2026-12-10T00:54:23.436596600Z |
| 4 | modify/file | a.txt | M | match |  |  | 2026-12-10T00:54:26.537932100Z |
| 4 | modify/file | a.txt | C | match |  |  | 2026-12-10T00:54:26.537932100Z |
| 5 | access/file | a.txt | A | match |  |  | 2026-12-10T00:54:29.675961000Z |
| 6 | copy/file | docs/a_copy.txt | B | match |  |  | 2026-12-10T00:54:32.793373200Z |
| 6 | copy/file | docs/a_copy.txt | M | match |  |  | 2026-12-10T00:54:32.793628300Z |
| 7 | copy_preserve/file | docs/b_keep.bin | B | match |  |  | 2026-12-10T00:54:35.922838100Z |
| 7 | copy_preserve/preserved | docs/b_keep.bin | M | match |  |  | 2026-12-10T00:54:23.436596600Z |
| 8 | rename/file | b_renamed.bin | C | match |  |  | 2026-12-10T00:54:39.056437000Z |
| 9 | delete/entry_presence | a.txt | M | match |  | true | 2026-12-10T00:54:26.537932100Z |
| 10 | create/file | c.txt | B | match |  |  | 2026-12-10T00:54:45.285957500Z |
| 11 | modify/file | c.txt | M | match |  |  | 2026-12-10T00:54:46.376564900Z |
| 11 | modify/file | c.txt | C | match |  |  | 2026-12-10T00:54:46.376564900Z |
| 12 | delete/entry_presence | docs/b_keep.bin | M | match |  | true | 2026-12-10T00:54:23.436596600Z |
| 12 | delete/parent | docs | M | match |  |  | 2026-12-10T00:54:49.480897500Z |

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
