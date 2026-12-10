# Derivation: exfat (match 1, coarse 10, differs 0, missing 4; total 15)

Same method as fat32; per-row result in `expected_rows.csv`. Precision: B 1 s, M 1 s, A 2 s (TSK hides 10 ms and the UTC offset, owner option B). Window `(t_start - r, t_end]` (shown times are floors). Body and istat agree to the second. Rename leaves exFAT file times unchanged, so only the root parent M (skipped) remains. Directory M only for the last op that touches it (mkdir, create, copy, copy_preserve, rename, delete). `create` expects file M only if no later GT op modifies the file. `copy_preserve` M (role `preserved`) must equal the source M after flooring to r = 1 s. `delete` is presence only (`entry_presence`).

| seq | op | field | observed (02:26:xx) | window | class |
| --- | --- | --- | --- | --- | --- |
| 1 | mkdir docs | B | 26 | (25.80, 27.73] | coarse |
| 1 | | M | skipped (docs touched by seq 6, 7, 12) | | - |
| 2 | create a.txt | B | no entry | | missing |
| 3 | create b.bin (final b_renamed.bin) | B | 33 | (32.81, 33.87] | coarse |
| 3 | | M | 33 | (32.81, 33.87] | coarse |
| 4 | modify a.txt | M | no entry | | missing |
| 5 | access a.txt | A | no entry | | missing |
| 6 | copy a.txt -> docs/a_copy.txt | B | 43 | (42.06, 43.13] | coarse |
| 6 | | M | 43 | (42.06, 43.13] | coarse |
| 7 | copy_preserve b.bin -> docs/b_keep.bin | B | 46 | (45.14, 46.21] | coarse |
| 7 | | M (preserved) | 33 = source M 33 | | coarse |
| 8 | rename b.bin | parent M | root, skipped | | none |
| 9 | delete a.txt | entry_presence | none exists | | missing |
| 10 | create c.txt | B | 55 | (54.40, 55.46] | coarse |
| 11 | modify c.txt | M | 56 | (55.47, 56.54] | coarse |
| 12 | delete docs/b_keep.bin | entry_presence | present, deleted | | match |
| 12 | | docs M | 59 | (58.55, 59.62] | coarse |

Totals: match 1, coarse 10, differs 0, missing 4 (seq 2, 4, 5, 9).
