//! Phase 3 report writers: CSV rows, a Markdown report and per-(fs, class) counts.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write},
};

pub struct ReportRow {
    pub fs: String,
    /// `compare` or `diff`.
    pub kind: String,
    pub seq: Option<u32>,
    pub op: String,
    pub path: String,
    pub field: String,
    pub class: String,
    pub delta_ms: Option<i64>,
    pub recovered: Option<bool>,
    pub resolution_ns: u64,
    /// Observed time in RFC 3339, or empty.
    pub time: String,
}

const CSV_HEADER: [&str; 11] = [
    "fs",
    "kind",
    "seq",
    "op",
    "path",
    "field",
    "class",
    "delta_ms",
    "recovered",
    "resolution_ns",
    "time",
];
const COMPARE_CLASSES: [&str; 4] = ["match", "coarse", "differs", "missing"];
const DIFF_CLASSES: [&str; 4] = ["same", "changed", "only_a", "only_b"];

fn opt_str<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(String::new, |x| x.to_string())
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|")
}

pub fn write_report_csv<W: Write>(rows: &[ReportRow], w: W) -> io::Result<()> {
    let mut wtr = csv::Writer::from_writer(w);
    wtr.write_record(CSV_HEADER)?;
    for r in rows {
        wtr.write_record(vec![
            r.fs.clone(),
            r.kind.clone(),
            opt_str(r.seq),
            r.op.clone(),
            r.path.clone(),
            r.field.clone(),
            r.class.clone(),
            opt_str(r.delta_ms),
            opt_str(r.recovered),
            r.resolution_ns.to_string(),
            r.time.clone(),
        ])?;
    }
    wtr.flush()
}

pub fn write_report_md<W: Write>(rows: &[ReportRow], hash_txt: Option<&str>, mut w: W) -> io::Result<()> {
    writeln!(w, "# Timeline report\n")?;

    writeln!(w, "## Evidence integrity\n")?;
    match hash_txt {
        Some(h) => writeln!(w, "```\n{}\n```\n", h.trim_end())?,
        None => writeln!(w, "not provided\n")?,
    }

    writeln!(w, "## Summary\n")?;
    let counts = class_counts(rows);
    for (kind, fixed) in [("compare", &COMPARE_CLASSES[..]), ("diff", &DIFF_CLASSES[..])] {
        let classes: Vec<&str> = fixed
            .iter()
            .copied()
            .filter(|c| rows.iter().any(|r| r.kind == kind && r.class == *c))
            .collect();
        if classes.is_empty() {
            continue;
        }
        let fss: BTreeSet<&str> = rows.iter().filter(|r| r.kind == kind).map(|r| r.fs.as_str()).collect();
        writeln!(w, "### {kind}\n")?;
        writeln!(w, "| fs | {} |", classes.join(" | "))?;
        writeln!(w, "|---|{}|", vec!["---:"; classes.len()].join("|"))?;
        for fs in fss {
            let cells: Vec<String> = classes
                .iter()
                .map(|c| counts.get(&(fs.to_owned(), c.to_string())).copied().unwrap_or(0).to_string())
                .collect();
            writeln!(w, "| {fs} | {} |", cells.join(" | "))?;
        }
        writeln!(w)?;
    }

    if rows.iter().any(|r| r.op.ends_with("/entry_presence")) {
        writeln!(w, "Delete rows only check that a deleted entry exists (presence, not time).\n")?;
    }

    writeln!(w, "## Detail\n")?;
    writeln!(w, "| seq | op | path | field | class | delta_ms | recovered | time |")?;
    writeln!(w, "|---|---|---|---|---|---:|---|---|")?;
    for r in rows {
        writeln!(
            w,
            "| {} | {} | {} | {} | {} | {} | {} | {} |",
            opt_str(r.seq),
            md_cell(&r.op),
            md_cell(&r.path),
            md_cell(&r.field),
            md_cell(&r.class),
            opt_str(r.delta_ms),
            opt_str(r.recovered),
            md_cell(&r.time)
        )?;
    }
    writeln!(w)?;

    writeln!(w, "## Resolution table\n")?;
    writeln!(w, "| fs | B | M | A | UTC offset |")?;
    writeln!(w, "|---|---|---|---|---|")?;
    writeln!(w, "| FAT32 | 1 s | 2 s | 1 day | not stored |")?;
    writeln!(w, "| exFAT | 1 s | 1 s | 2 s | unknown |")?;
    writeln!(w, "| NTFS | 100 ns | 100 ns | 100 ns | UTC |\n")?;
    writeln!(
        w,
        "FAT and exFAT hold finer values on disk (FAT create and exFAT B/M carry 10 ms, exFAT stores a UTC offset), \
         but TSK 4.15 does not expose them.\n"
    )?;
    writeln!(
        w,
        "FAT and exFAT times are printed with Z but assume TZ=UTC: the real UTC offset is unknown.\n"
    )?;

    writeln!(w, "## Limitations\n")?;
    writeln!(w, "See docs/tsk-limitations.md in the repository.")?;
    Ok(())
}

/// Row counts keyed by (fs, class).
pub fn class_counts(rows: &[ReportRow]) -> BTreeMap<(String, String), usize> {
    let mut m = BTreeMap::new();
    for r in rows {
        *m.entry((r.fs.clone(), r.class.clone())).or_insert(0) += 1;
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(fs: &str, kind: &str, class: &str) -> ReportRow {
        ReportRow {
            fs: fs.into(),
            kind: kind.into(),
            seq: Some(1),
            op: "mac".into(),
            path: "a.txt".into(),
            field: "M".into(),
            class: class.into(),
            delta_ms: None,
            recovered: None,
            resolution_ns: 2_000_000_000,
            time: String::new(),
        }
    }

    fn md(rows: &[ReportRow], hash: Option<&str>) -> String {
        let mut out = Vec::new();
        write_report_md(rows, hash, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn counts_by_fs_and_class() {
        let rows = [row("fat32", "compare", "match"), row("fat32", "compare", "match"), row("exfat", "compare", "missing")];
        let c = class_counts(&rows);
        assert_eq!(c[&("fat32".to_string(), "match".to_string())], 2);
        assert_eq!(c[&("exfat".to_string(), "missing".to_string())], 1);
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn csv_quotes_comma_and_quote_in_path() {
        let mut r = row("fat32", "compare", "match");
        r.seq = Some(3);
        r.path = r#"dir/a, "b".txt"#.into();
        r.field = "B".into();
        r.resolution_ns = 1_000_000_000;
        let mut out = Vec::new();
        write_report_csv(&[r], &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "fs,kind,seq,op,path,field,class,delta_ms,recovered,resolution_ns,time\n\
             fat32,compare,3,mac,\"dir/a, \"\"b\"\".txt\",B,match,,,1000000000,\n"
        );
    }

    #[test]
    fn md_escapes_pipe_in_path() {
        let mut r = row("ntfs", "diff", "changed");
        r.path = "x|y".into();
        assert!(md(&[r], None).contains("| 1 | mac | x\\|y | M | changed |"));
    }

    #[test]
    fn summary_compare_table() {
        let rows = [
            row("fat32", "compare", "match"),
            row("fat32", "compare", "match"),
            row("fat32", "compare", "coarse"),
            row("exfat", "compare", "missing"),
        ];
        let out = md(&rows, None);
        assert!(out.contains("| fs | match | coarse | missing |"));
        assert!(out.contains("| fat32 | 2 | 1 | 0 |"));
        assert!(out.contains("| exfat | 0 | 0 | 1 |"));
    }

    #[test]
    fn summary_diff_table() {
        let rows = [row("ntfs", "diff", "same"), row("ntfs", "diff", "changed")];
        let out = md(&rows, None);
        assert!(out.contains("| fs | same | changed |"));
        assert!(out.contains("| ntfs | 1 | 1 |"));
        assert!(!out.contains("only_a"));
    }

    #[test]
    fn delete_presence_note_only_when_present() {
        let mut r = row("ntfs", "compare", "match");
        r.op = "delete/entry_presence".into();
        assert!(md(&[r], None).contains("(presence, not time)"));
        assert!(!md(&[row("ntfs", "compare", "match")], None).contains("presence"));
    }

    #[test]
    fn hash_block_present_or_absent() {
        assert!(md(&[], Some("abc  image.dd\n")).contains("```\nabc  image.dd\n```"));
        let absent = md(&[], None);
        assert!(absent.contains("not provided"));
        assert!(!absent.contains("```"));
    }
}
