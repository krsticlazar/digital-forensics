# Derivation: fat32 (match 1, coarse 10, differs 0, missing 4; total 15)

Hand-derived from groundtruth.csv, body.txt, istat-*.txt and the precision table (B 1 s, M 2 s, A 1 day). Per-row result: `expected_rows.csv`. Shown FAT times are floors of the true time, so the window is `(t_start - r, t_end]` (no `+ r` above). Class: inside and r < 1 s = match, inside and r >= 1 s = coarse, outside = differs (delta_ms to the nearest edge), no event = missing.

Rules applied:
- A directory M is expected only for the last op touching that directory; only mkdir, create, copy, copy_preserve, rename and delete touch one (not modify/access). The root has no entry and is skipped.
- `create`/`copy` expects file M only if no later GT op modifies that file (a.txt: seq 4; c.txt: seq 11).
- `copy_preserve` (seq 7): B in the op window; M (role `preserved`) must equal the source M after flooring both to r (r = 2 s here: coarse).
- FAT rename leaves file times alone; the only parent M is the root, skipped.
- `delete` is presence only (role `entry_presence`): a deleted entry that exists is match, otherwise missing.

| seq | op | field | observed (23:23:xx) | window | class |
| --- | --- | --- | --- | --- | --- |
| 1 | mkdir docs | B | 06 | (05.43, 07.04] | coarse |
| 1 | | M | skipped (docs touched again by seq 6, 7, 12) | | - |
| 2 | create a.txt | B | no entry (slot reused by c.txt) | | missing |
| 3 | create b.bin (final b_renamed.bin) | B | 13 | (12.16, 13.23] | coarse |
| 3 | | M | 12 | (11.16, 13.23] | coarse |
| 4 | modify a.txt | M | no entry | | missing |
| 5 | access a.txt | A | no entry | | missing |
| 6 | copy a.txt -> docs/a_copy.txt | B | 22 | (21.45, 22.53] | coarse |
| 6 | | M | 22 | (20.45, 22.53] | coarse |
| 7 | copy_preserve b.bin -> docs/b_keep.bin | B | 25 | (24.54, 25.62] | coarse |
| 7 | | M (preserved) | 12 = source M 12 (both floor to 12) | | coarse |
| 8 | rename b.bin | parent M | root, skipped | | none |
| 9 | delete a.txt | entry_presence | none exists | | missing |
| 10 | create c.txt | B | 34 | (33.86, 34.95] | coarse |
| 11 | modify c.txt | M | 34 | (33.96, 36.01] | coarse |
| 12 | delete docs/b_keep.bin | entry_presence | present, deleted | | match |
| 12 | | docs M | 38 | (37.03, 39.11] | coarse |

Totals: match 1 (seq 12 entry), coarse 10 (seq 1, 3x2, 6x2, 7x2, 10, 11, 12 docs M), differs 0, missing 4 (seq 2, 4, 5, 9).

Shifted case (`groundtruth_shifted.csv`, `expected_rows_shifted.csv`): seq 10 moved 10 s earlier, window (23.86 - 10, 34.95 - 10] = (23:23:23.857, 23:23:24.945]. c.txt B shows 34, above the upper edge: delta = 34.000 - 24.945427094 = 9.054572906 s, so differs, delta_ms 9055 (rounded away from zero). All other rows are unchanged.
