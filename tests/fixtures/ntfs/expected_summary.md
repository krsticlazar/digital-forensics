# Derivation: ntfs (match 18, coarse 0, differs 0, missing 0; total 18)

Precision 100 ns for every field, so any event inside the window is match, never coarse. SI times are used. Window = [t_start - 100 ns, t_end + 100 ns]. Directory M only for the last op touching it (docs M: seq 12). `create` expects file M only if no later GT op modifies the file (a.txt, c.txt: no M expectation). Rename expects SI C only (no FN expectation). Seq 7 is `copy_preserve`: B in the op window, M (preserved) equal to the source M. Deleted entries exist for a.txt and docs/b_keep.bin, so both deletes are match.

| seq | op | expected | observed (00:54:xx) | class |
| --- | --- | --- | --- | --- |
| 1 | mkdir docs | B | 16.6128 in [16.609, 17.327] | match |
| 2 | create a.txt | B | 20.3361 in [20.334, 20.407] | match |
| 3 | create b.bin | B, M | 23.4179, 23.4366 in [23.416, 23.529] | match x2 |
| 4 | modify a.txt | M, C | 26.5379 both in [26.536, 26.665] | match x2 |
| 5 | access a.txt | A | 29.6760 in [29.674, 29.765] | match |
| 6 | copy a_copy.txt | B, M | 32.7934, 32.7936 in [32.775, 32.909] | match x2 |
| 7 | copy_preserve b_keep.bin | B | 35.9228 in [35.920, 36.044] | match |
| 7 | | M (preserved) | 23.4365966 = source M 23.4365966 exactly | match |
| 8 | rename b_renamed.bin | SI C | 39.0564 in [39.053, 39.188] | match |
| 9 | delete a.txt | deleted entry | present, deleted | match (recovered=true) |
| 10 | create c.txt | B | 45.2860 in [45.284, 45.366] | match |
| 11 | modify c.txt | M, C | 46.3766 both in [46.374, 46.468] | match x2 |
| 12 | delete docs/b_keep.bin | deleted entry | present, deleted | match (recovered=true) |
| 12 | | docs M | 49.4809 in [49.479, 49.555] | match |

Totals: match 18, no coarse, differs, or missing. Rename parent M (root) is skipped.
