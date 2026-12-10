# Derivation: ntfs (match 18, coarse 0, differs 0, missing 0; total 18)

Per-row result in `expected_rows.csv`. Precision 100 ns for every field, so any event inside the window is match, never coarse. SI times are used. Window `(t_start - 100 ns, t_end]`. Directory M only for the last op that touches it (docs M: seq 12). `create` expects file M only if no later GT op modifies the file (a.txt, c.txt: none). Rename expects SI C only (no FN expectation). `copy_preserve` M (role `preserved`) equals the source M exactly. `delete` is presence only (`entry_presence`); deleted entries exist for a.txt and docs/b_keep.bin, so both are match.

| seq | op | field | observed (00:54:xx) | window | class |
| --- | --- | --- | --- | --- | --- |
| 1 | mkdir docs | B | 16.6128 | (16.609, 17.327] | match |
| 2 | create a.txt | B | 20.3361 | (20.334, 20.407] | match |
| 3 | create b.bin | B, M | 23.4179, 23.4366 | (23.416, 23.529] | match x2 |
| 4 | modify a.txt | M, C | 26.5379 both | (26.536, 26.665] | match x2 |
| 5 | access a.txt | A | 29.6760 | (29.674, 29.765] | match |
| 6 | copy a_copy.txt | B, M | 32.7934, 32.7936 | (32.775, 32.909] | match x2 |
| 7 | copy_preserve b_keep.bin | B | 35.9228 | (35.920, 36.044] | match |
| 7 | | M (preserved) | 23.4365966 = source M exactly | | match |
| 8 | rename b_renamed.bin | SI C | 39.0564 | (39.053, 39.188] | match |
| 9 | delete a.txt | entry_presence | present, deleted | | match |
| 10 | create c.txt | B | 45.2860 | (45.284, 45.366] | match |
| 11 | modify c.txt | M, C | 46.3766 both | (46.374, 46.468] | match x2 |
| 12 | delete docs/b_keep.bin | entry_presence | present, deleted | | match |
| 12 | | docs M | 49.4809 | (49.479, 49.555] | match |

Totals: match 18, no coarse, differs or missing. Rename parent M (root) is skipped.
