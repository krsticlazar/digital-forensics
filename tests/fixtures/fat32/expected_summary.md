# Derivation: fat32 (match 1, coarse 10, differs 0, missing 4; total 15)

Hand-derived from groundtruth.csv, body.txt, istat-*.txt and the precision table (B 1 s, M 2 s, A 1 day). Window = [t_start - r, t_end + r]. Class: inside window and r < 1 s = match, inside and r >= 1 s = coarse, outside = differs, no event = missing. Body and istat agree to the second, so one event per field.

Rules applied:
- A directory M is expected only for the last op touching that directory; the root has no entry and is skipped.
- `create` expects M on the file only if no later GT op modifies that file (a.txt: modified by seq 4; c.txt: modified by seq 11; no M expectation for those creates).
- Seq 7 is `copy_preserve`: B on the destination in the op window; M (role `preserved`) must equal the source file's M, window [srcM - r, srcM + r].
- FAT rename: file times unchanged; the only parent M is the root, skipped.
- A deleted entry that exists counts as match (presence, recovered=true).

| seq | op | expected | observed | class |
| --- | --- | --- | --- | --- |
| 1 | mkdir docs | B | 23:23:06 in [05.43, 08.04] | coarse |
| 1 | | M | skipped (docs touched again by seq 6, 7, 12) | - |
| 2 | create a.txt | B | no entry (slot reused by c.txt) | missing |
| 3 | create b.bin (final b_renamed.bin) | B | 23:23:13 in [12.16, 14.23] | coarse |
| 3 | | M | 23:23:12 in [11.16, 15.23] | coarse |
| 4 | modify a.txt | M | no entry | missing |
| 5 | access a.txt | A | no entry | missing |
| 6 | copy a.txt -> docs/a_copy.txt | B | 23:23:22 in [21.45, 23.53] | coarse |
| 6 | | M | 23:23:22 in [20.45, 24.53] | coarse |
| 7 | copy_preserve b.bin -> docs/b_keep.bin | B | 23:23:25 in [24.54, 26.62] | coarse |
| 7 | | M (preserved) | 23:23:12 = source M 23:23:12, inside [10, 14] | coarse |
| 8 | rename b.bin | parent M | root, skipped | none |
| 9 | delete a.txt | deleted entry | none exists | missing (recovered=false) |
| 10 | create c.txt | B | 23:23:34 in [33.86, 35.95] | coarse |
| 11 | modify c.txt | M | 23:23:34 in [33.96, 38.01] | coarse |
| 12 | delete docs/b_keep.bin | deleted entry | present, deleted | match (recovered=true) |
| 12 | | docs M | 23:23:38 in [37.03, 41.11] | coarse |

Totals: match 1 (seq 12), coarse 10 (seq 1, 3x2, 6x2, 7x2, 10, 11, 12 docs M), differs 0, missing 4 (seq 2, 4, 5, 9).
