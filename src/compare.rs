//! Compares a timeline against ground truth: which expected events exist and how close they are.

use crate::timeline::{Attr, Event, Field, Ts};
use anyhow::{bail, Context, Result};
use chrono::DateTime;
use std::io::Read;

const MS: i128 = 1_000_000;
const SEC: u64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GtRow {
    pub seq: u32,
    pub op: String,
    /// Without a leading `/`.
    pub path: String,
    pub dest: Option<String>,
    pub t_start_ns: i128,
    pub t_end_ns: i128,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Match,
    Coarse,
    Differs,
    Missing,
}

impl Class {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Match => "match",
            Self::Coarse => "coarse",
            Self::Differs => "differs",
            Self::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classified {
    pub seq: u32,
    pub op: String,
    pub path: String,
    /// `file`, `parent` (parent directory), `preserved` (copy_preserve
    /// M, expected equal to the source M) or `entry_presence` (a deleted entry exists; presence only, no time check).
    pub role: String,
    pub field: Field,
    pub class: Class,
    /// Signed distance to the nearest window edge in ms, rounded away from zero; only for Differs.
    pub delta_ms: Option<i64>,
    pub recovered: Option<bool>,
    pub resolution_ns: u64,
    pub event_time: Option<Ts>,
}

const GT_HEADER: [&str; 6] = ["seq", "op", "path", "dest", "t_start_utc", "t_end_utc"];

fn rfc_ns(s: &str) -> Result<i128> {
    let dt = DateTime::parse_from_rfc3339(s).with_context(|| format!("bad time `{s}`"))?;
    Ok(i128::from(dt.timestamp()) * i128::from(SEC) + i128::from(dt.timestamp_subsec_nanos()))
}

fn ts_ns(ts: Ts) -> i128 {
    i128::from(ts.secs) * i128::from(SEC) + i128::from(ts.nanos)
}

/// Reads `groundtruth.csv`, sorted by `seq`.
pub fn read_groundtruth<R: Read>(reader: R) -> Result<Vec<GtRow>> {
    let mut r = csv::Reader::from_reader(reader);
    if r.headers()?.iter().ne(GT_HEADER) {
        bail!("unexpected groundtruth CSV header");
    }
    let mut rows = Vec::new();
    for (index, rec) in r.records().enumerate() {
        let rec = rec?;
        let row = (|| -> Result<GtRow> {
            let f = |i: usize| rec.get(i).unwrap_or("");
            let norm = |p: &str| p.trim_start_matches('/').to_owned();
            Ok(GtRow {
                seq: f(0).parse().with_context(|| format!("bad seq `{}`", f(0)))?,
                op: f(1).to_owned(),
                path: norm(f(2)),
                dest: Some(norm(f(3))).filter(|d| !d.is_empty()),
                t_start_ns: rfc_ns(f(4))?,
                t_end_ns: rfc_ns(f(5))?,
            })
        })()
        .with_context(|| format!("groundtruth row {}", index + 1))?;
        rows.push(row);
    }
    rows.sort_by_key(|r| r.seq);
    Ok(rows)
}

/// The name `path` has at the end of the run, following every `rename` row after `seq`.
/// shortcut: exact-path renames only; a renamed directory does not rename its children (the lab
/// script never renames directories), and a name reused after a delete is not told apart.
pub fn final_path(gt: &[GtRow], seq: u32, path: &str) -> String {
    let mut cur = path.to_owned();
    for r in gt.iter().filter(|r| r.seq > seq && r.op == "rename") {
        if r.path == cur {
            cur = r.dest.clone().unwrap_or(cur);
        }
    }
    cur
}

fn parent(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(d, _)| d)
}

/// The path the operation's expectations apply to, under its final name.
fn target(gt: &[GtRow], row: &GtRow) -> String {
    let p = match row.op.as_str() {
        "copy" | "copy_preserve" | "rename" => row.dest.as_deref().unwrap_or(&row.path),
        _ => &row.path,
    };
    final_path(gt, row.seq, p)
}

/// Directories whose own M time this operation changes (the root has no entry, so `""` is dropped).
fn touched(gt: &[GtRow], row: &GtRow) -> Vec<String> {
    let t = target(gt, row);
    // modify and access leave directory times alone.
    let mut v = match row.op.as_str() {
        "mkdir" | "create" | "copy" | "copy_preserve" | "rename" | "delete" => vec![parent(&t).to_owned()],
        _ => return vec![],
    };
    match row.op.as_str() {
        "mkdir" => v.push(t),
        "rename" => v.push(parent(&row.path).to_owned()),
        _ => {}
    }
    v.retain(|d| !d.is_empty());
    v
}

/// The (op, fs) table: (role, field) pairs. `ntfs` is the only fs-specific axis: on FAT and exFAT
/// a rename leaves the file's times alone, so only the parent directory M remains.
/// shortcut: FAT/exFAT modify and access expectations are emitted as for NTFS; whether the time can
/// be seen (FAT access is date-only) is left to the resolution in the classifier.
fn expected(op: &str, ntfs: bool) -> Vec<(&'static str, Field)> {
    use Field::{A, B, C, M};
    match op {
        "mkdir" | "create" => vec![("file", B), ("file", M), ("parent", M)],
        "modify" if ntfs => vec![("file", M), ("file", C)],
        "modify" => vec![("file", M)],
        "access" => vec![("file", A)],
        "copy" => vec![("file", B), ("file", M), ("parent", M)],
        "copy_preserve" => vec![("file", B), ("preserved", M), ("parent", M)],
        "rename" if ntfs => vec![("file", C), ("parent", M)],
        "rename" => vec![("parent", M)],
        "delete" => vec![("entry_presence", Field::M), ("parent", M)],
        _ => vec![],
    }
}

/// Whether `ts` is in `(lo, hi]` and its signed ns distance to the nearest edge (0 inside). Shown FAT/exFAT
/// times are floors of the true time, so the window is open at `start - r` and closed at `end`.
fn window(ts: i128, lo: i128, hi: i128) -> (bool, i128) {
    if ts <= lo {
        (false, ts - lo)
    } else if ts > hi {
        (false, ts - hi)
    } else {
        (true, 0)
    }
}

fn ceil_ms(ns: i128) -> i64 {
    (ns.signum() * (ns.abs() + MS - 1) / MS) as i64
}

fn find<'a>(events: &'a [Event], path: &str, field: Field, attr: Option<Attr>) -> impl Iterator<Item = &'a Event> {
    let abs = format!("/{path}");
    events.iter().filter(move |e| e.path == abs && e.field == field && e.attr == attr)
}

/// Resolution for a field with no matching event: taken from any event of that field.
fn fallback_res(events: &[Event], field: Field) -> u64 {
    events.iter().find(|e| e.field == field).map_or(0, |e| e.resolution_ns)
}

/// Classifies every expected (op, role, field). Time math is in i128 ns.
/// shortcut: a directory's M is only the last change to it, so a directory-M expectation is emitted
/// only for the last ground-truth op touching that directory; top-level parents (the root) are
/// not in the body file and are skipped. A create/copy file M is likewise emitted only if no later
/// `modify` of that file overwrites it. No `$FILE_NAME` expectation: ntfs-3g leaves FN times at their
/// creation values after a rename (docs/tsk-limitations.md section 5).
pub fn classify(gt: &[GtRow], events: &[Event], fs: &str) -> Vec<Classified> {
    let ntfs = fs == "ntfs";
    let mut out = Vec::new();
    for row in gt {
        let tgt = target(gt, row);
        for (role, field) in expected(&row.op, ntfs) {
            let path = if role == "parent" { parent(&tgt).to_owned() } else { tgt.clone() };
            let dir_m = field == Field::M && (role == "parent" || (role == "file" && row.op == "mkdir"));
            let file_m = field == Field::M
                && role == "file"
                && matches!(row.op.as_str(), "create" | "copy")
                && gt.iter().any(|r| r.seq > row.seq && r.op == "modify" && target(gt, r) == tgt);
            if path.is_empty() || file_m || (dir_m && gt.iter().any(|r| r.seq > row.seq && touched(gt, r).contains(&path))) {
                continue;
            }
            let attr = ntfs.then_some(Attr::Si);
            out.push(classify_one(gt, events, row, role, field, &path, attr));
        }
    }
    out
}

fn classify_one(gt: &[GtRow], events: &[Event], row: &GtRow, role: &str, field: Field, path: &str, attr: Option<Attr>) -> Classified {
    let mut c = Classified {
        seq: row.seq,
        op: row.op.clone(),
        path: path.to_owned(),
        role: role.to_owned(),
        field,
        class: Class::Missing,
        delta_ms: None,
        recovered: None,
        resolution_ns: fallback_res(events, field),
        event_time: None,
    };
    if role == "entry_presence" {
        // Presence only: a deleted entry counts as a Match whatever its resolution.
        let abs = format!("/{path}");
        let mut dead = events.iter().filter(|e| e.path == abs && e.deleted && e.attr == attr);
        let first = dead.clone().find(|e| e.field == field).or_else(|| dead.next());
        c.recovered = Some(first.is_some());
        if let Some(e) = first {
            (c.class, c.resolution_ns, c.event_time) = (Class::Match, e.resolution_ns, Some(e.ts));
        }
        return c;
    }
    // A preserved M is expected to equal the source file's M event once both are floored to the
    // destination event's resolution; any other field must fall in the op window.
    let src = (role == "preserved").then(|| find(events, &final_path(gt, row.seq, &row.path), Field::M, attr).next().map(|s| ts_ns(s.ts)));
    let best = find(events, path, field, attr)
        .filter_map(|e| {
            let (t, r) = (ts_ns(e.ts), i128::from(e.resolution_ns));
            let (inside, d) = match src {
                Some(Some(s)) => {
                    let r = r.max(1);
                    (t.div_euclid(r) == s.div_euclid(r), t - s)
                }
                Some(None) => return None,
                None => window(t, row.t_start_ns - r, row.t_end_ns),
            };
            Some((inside, d, e))
        })
        .min_by_key(|(inside, d, _)| (!inside, d.abs()));
    if let Some((inside, d, e)) = best {
        c.resolution_ns = e.resolution_ns;
        c.event_time = Some(e.ts);
        (c.class, c.delta_ms) = match (inside, e.resolution_ns >= SEC) {
            (true, false) => (Class::Match, None),
            (true, true) => (Class::Coarse, None),
            _ => (Class::Differs, Some(ceil_ms(d))),
        };
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{body::parse_body, istat::parse_istat, timeline::build_events, tsk::FsType};

    fn dir(name: &str) -> String {
        format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn gt(name: &str) -> Vec<GtRow> {
        read_groundtruth(std::fs::File::open(format!("{}/groundtruth.csv", dir(name))).unwrap()).unwrap()
    }

    fn events(name: &str, fs: FsType) -> Vec<Event> {
        let root = dir(name);
        let body = parse_body(&std::fs::read_to_string(format!("{root}/body.txt")).unwrap()).unwrap();
        let istats: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("istat-"))
            .map(|p| parse_istat(&std::fs::read_to_string(p).unwrap(), fs).unwrap())
            .collect();
        build_events(fs, &body, &istats)
    }

    fn one<'a>(out: &'a [Classified], seq: u32, role: &str, field: Field) -> &'a Classified {
        let v: Vec<_> = out.iter().filter(|c| c.seq == seq && c.role == role && c.field == field).collect();
        assert_eq!(v.len(), 1, "seq {seq} {role} {field:?}");
        v[0]
    }

    #[test]
    fn reads_groundtruth_and_tracks_renames_on_all_fs() {
        for name in ["fat32", "exfat", "ntfs"] {
            let g = gt(name);
            assert_eq!(g.len(), 12);
            // b.bin is created (3) and renamed (8): it is matched under its final name.
            assert_eq!(final_path(&g, 3, "b.bin"), "b_renamed.bin");
            assert_eq!(final_path(&g, 8, "b_renamed.bin"), "b_renamed.bin");
            assert_eq!(final_path(&g, 9, "a.txt"), "a.txt");
            assert_eq!(g[7].dest.as_deref(), Some("b_renamed.bin"));
        }
        let g = gt("fat32");
        // 2026-12-09T23:23:06.428733424Z; fat32 body gives docs B = 1796858586 s.
        assert_eq!(g[0].t_start_ns, 1_796_858_586 * 1_000_000_000 + 428_733_424);
        assert!(g[0].dest.is_none());
    }

    #[test]
    fn rejects_bad_groundtruth() {
        assert!(read_groundtruth("a,b\n".as_bytes()).is_err());
        let bad = "seq,op,path,dest,t_start_utc,t_end_utc\n1,create,a,,nope,nope\n";
        assert!(read_groundtruth(bad.as_bytes()).is_err());
    }

    #[test]
    fn ntfs_match_rename_and_directory_m() {
        let out = classify(&gt("ntfs"), &events("ntfs", FsType::Ntfs), "ntfs");
        // copy a.txt -> docs/a_copy.txt, B = 00:54:32.7933732 inside [32.7749, 32.9088].
        let c = one(&out, 6, "file", Field::B);
        assert_eq!((c.class, c.path.as_str(), c.resolution_ns, c.delta_ms), (Class::Match, "docs/a_copy.txt", 100, None));
        assert_eq!(c.event_time, Some(Ts { secs: 1_796_864_072, nanos: 793_373_200 }));
        // rename: SI C of b_renamed.bin = 00:54:39.0564370 inside the window.
        assert_eq!(one(&out, 8, "file", Field::C).class, Class::Match);
        // No FN expectation for rename; create M of a.txt is overwritten by the modify (seq 4).
        assert!(!out.iter().any(|c| c.role == "file_fn"));
        assert!(!out.iter().any(|c| c.seq == 2 && c.role == "file" && c.field == Field::M));
        assert!(out.iter().any(|c| c.seq == 3 && c.role == "file" && c.field == Field::M));
        // docs M = 00:54:49.4808975 comes from the last op touching docs (delete, seq 12).
        assert_eq!(one(&out, 12, "parent", Field::M).class, Class::Match);
        // Earlier docs M expectations and the mkdir M are overwritten by later ops: not emitted.
        assert!(!out.iter().any(|c| c.seq == 6 && c.role == "parent"));
        assert!(!out.iter().any(|c| c.seq == 1 && c.field == Field::M));
        // Delete keeps the deleted entry: a.txt is recovered.
        let d = one(&out, 9, "entry_presence", Field::M);
        assert_eq!((d.class, d.recovered), (Class::Match, Some(true)));
    }

    #[test]
    fn fat32_coarse_missing_and_recovered() {
        let out = classify(&gt("fat32"), &events("fat32", FsType::Fat32), "fat32");
        // copy a.txt -> docs/a_copy.txt: B = 23:23:22 (1 s) inside [21.446, 23.532].
        let c = one(&out, 6, "file", Field::B);
        assert_eq!((c.class, c.resolution_ns, c.delta_ms), (Class::Coarse, 1_000_000_000, None));
        // a.txt's directory slot was reused by c.txt: nothing to find.
        let m = one(&out, 2, "file", Field::B);
        assert_eq!((m.class, m.event_time, m.resolution_ns), (Class::Missing, None, 1_000_000_000));
        let gone = one(&out, 9, "entry_presence", Field::M);
        assert_eq!((gone.class, gone.recovered), (Class::Missing, Some(false)));
        // docs/b_keep.bin is still a deleted entry.
        let kept = one(&out, 12, "entry_presence", Field::M);
        assert_eq!((kept.class, kept.recovered), (Class::Match, Some(true)));
        // create b.bin B = 23:23:13 is found under the final name b_renamed.bin.
        let b = one(&out, 3, "file", Field::B);
        assert_eq!((b.path.as_str(), b.class), ("b_renamed.bin", Class::Coarse));
        // FAT rename: file times unchanged, only (root) parent M, which is skipped.
        assert!(!out.iter().any(|c| c.seq == 8));
    }

    #[test]
    fn exfat_class_follows_event_resolution() {
        let ev = events("exfat", FsType::Exfat);
        let out = classify(&gt("exfat"), &ev, "exfat");
        // a_copy.txt B = 02:26:43.000 is a floor of the true time, window (43.0628 - r, 43.1301]: inside
        // only if r > 62.8 ms; the expectation comes from the declared resolution, not from the classifier.
        let c = one(&out, 6, "file", Field::B);
        let table = crate::timeline::RESOLUTION_NS.iter().find(|(f, _)| *f == FsType::Exfat).unwrap().1;
        assert_eq!(c.resolution_ns, table[Field::B as usize]);
        assert_eq!(c.class, Class::Coarse);
        assert_eq!(one(&out, 3, "file", Field::B).path, "b_renamed.bin");
        assert_eq!(one(&out, 9, "entry_presence", Field::M).recovered, Some(false));
        assert_eq!(one(&out, 12, "entry_presence", Field::M).recovered, Some(true));
    }

    fn ev(path: &str, field: Field, secs: i64, nanos: u32, res: u64) -> Event {
        Event {
            fs: "ntfs".into(),
            inode: "1".into(),
            path: format!("/{path}"),
            deleted: false,
            attr: Some(Attr::Si),
            field,
            ts: Ts { secs, nanos },
            resolution_ns: res,
            utc_offset_min: None,
            source: "istat".into(),
            flag: None,
        }
    }

    fn row(seq: u32, op: &str, path: &str, dest: &str, start_s: i128, end_s: i128) -> GtRow {
        GtRow {
            seq,
            op: op.into(),
            path: path.into(),
            dest: Some(dest.to_owned()).filter(|d| !d.is_empty()),
            t_start_ns: start_s * 1_000_000_000,
            t_end_ns: end_s * 1_000_000_000,
        }
    }

    #[test]
    fn differs_reports_delta_to_nearest_edge() {
        let g = [row(1, "create", "f", "", 100, 101)];
        // B 4.5 s after the window end (no upper slack): 4500 ms; M 2 s before the start (1.9999999 s -> 2000 ms).
        let events = [ev("f", Field::B, 105, 500_000_000, 100), ev("f", Field::M, 98, 0, 100)];
        let out = classify(&g, &events, "ntfs");
        let b = one(&out, 1, "file", Field::B);
        assert_eq!((b.class, b.delta_ms), (Class::Differs, Some(4500)));
        let m = one(&out, 1, "file", Field::M);
        assert_eq!((m.class, m.delta_ms), (Class::Differs, Some(-2000)));
    }

    #[test]
    fn window_is_open_below_and_closed_above() {
        let g = [row(1, "create", "f", "", 100, 101)];
        let at = |secs, nanos, res| classify(&g, &[ev("f", Field::B, secs, nanos, res)], "ntfs")[0].class;
        // Upper edge inclusive, a floored time above the end is outside; lower edge start - r exclusive.
        assert_eq!(at(101, 0, 1_000_000_000), Class::Coarse);
        assert_eq!(at(102, 0, 1_000_000_000), Class::Differs);
        assert_eq!(at(101, 1, 100), Class::Differs);
        assert_eq!(at(99, 0, 1_000_000_000), Class::Differs);
        assert_eq!(at(99, 1, 1_000_000_000), Class::Coarse);
    }

    #[test]
    fn directory_m_ignores_modify_and_access() {
        let g = [row(1, "mkdir", "d", "", 10, 11), row(2, "create", "d/f", "", 20, 21), row(3, "modify", "d/f", "", 30, 31), row(4, "access", "d/f", "", 40, 41)];
        assert_eq!(touched(&g, &g[2]), Vec::<String>::new());
        assert_eq!(touched(&g, &g[3]), Vec::<String>::new());
        // The create (seq 2) is still the last op touching d.
        let events = [ev("d", Field::M, 20, 500, 100)];
        let out = classify(&g, &events, "ntfs");
        assert_eq!(one(&out, 2, "parent", Field::M).class, Class::Match);
    }

    #[test]
    fn copy_preserve_expects_source_m() {
        let g = [row(1, "create", "s", "", 10, 11), row(2, "copy_preserve", "s", "d", 50, 51)];
        let events = [
            ev("s", Field::M, 10, 500, 100),
            ev("d", Field::B, 50, 0, 100),
            ev("d", Field::M, 10, 500, 100),
        ];
        let out = classify(&g, &events, "ntfs");
        assert_eq!(one(&out, 2, "preserved", Field::M).class, Class::Match);
        assert_eq!(one(&out, 2, "file", Field::B).class, Class::Match);
        // A dest M stamped with the copy time instead differs from the source time.
        let events = [ev("s", Field::M, 10, 500, 100), ev("d", Field::M, 50, 0, 100)];
        let c = classify(&g, &events, "ntfs");
        assert_eq!(one(&c, 2, "preserved", Field::M).class, Class::Differs);
        // FAT-like r = 2 s: equal after flooring is coarse, 1 s apart across a 2 s boundary differs.
        let events = [ev("s", Field::M, 11, 0, 2_000_000_000), ev("d", Field::M, 10, 0, 2_000_000_000)];
        assert_eq!(one(&classify(&g, &events, "ntfs"), 2, "preserved", Field::M).class, Class::Coarse);
        let events = [ev("s", Field::M, 11, 0, 2_000_000_000), ev("d", Field::M, 9, 0, 2_000_000_000)];
        let c = classify(&g, &events, "ntfs");
        assert_eq!((one(&c, 2, "preserved", Field::M).class, one(&c, 2, "preserved", Field::M).delta_ms), (Class::Differs, Some(-2000)));
    }
}
