# Derivation: exfat (match 1, coarse 10, differs 0, missing 4; total 15)

Same method as fat32. Precision: B 1 s, M 1 s, A 2 s (TSK hides 10 ms and the UTC offset, owner option B). Body and istat agree to the second. Rename leaves exFAT file times unchanged, so only the root parent M (skipped) remains. Directory M only for the last op touching it. `create` expects file M only if no later GT op modifies the file (a.txt, c.txt: no M expectation). Seq 7 is `copy_preserve`: B in the op window, M (preserved) equal to the source M, window [srcM - 1 s, srcM + 1 s].

| seq | op | expected | observed | class |
| --- | --- | --- | --- | --- |
| 1 | mkdir docs | B | 02:26:26 in [25.80, 28.73] | coarse |
| 1 | | M | skipped (docs touched by seq 6, 7, 12) | - |
| 2 | create a.txt | B | no entry | missing |
| 3 | create b.bin (final b_renamed.bin) | B | 02:26:33 in [32.81, 34.87] | coarse |
| 3 | | M | 02:26:33 in [32.81, 34.87] | coarse |
| 4 | modify a.txt | M | no entry | missing |
| 5 | access a.txt | A | no entry | missing |
| 6 | copy a.txt -> docs/a_copy.txt | B | 02:26:43 in [42.06, 44.13] | coarse |
| 6 | | M | 02:26:43 in [42.06, 44.13] | coarse |
| 7 | copy_preserve b.bin -> docs/b_keep.bin | B | 02:26:46 in [45.14, 47.21] | coarse |
| 7 | | M (preserved) | 02:26:33 = source M 02:26:33, inside [32, 34] | coarse |
| 8 | rename b.bin | parent M | root, skipped | none |
| 9 | delete a.txt | deleted entry | none exists | missing (recovered=false) |
| 10 | create c.txt | B | 02:26:55 in [54.40, 56.46] | coarse |
| 11 | modify c.txt | M | 02:26:56 in [55.47, 57.54] | coarse |
| 12 | delete docs/b_keep.bin | deleted entry | present, deleted | match (recovered=true) |
| 12 | | docs M | 02:26:59 in [58.55, 60.62] | coarse |

Totals: match 1, coarse 10, differs 0, missing 4 (seq 2, 4, 5, 9).
