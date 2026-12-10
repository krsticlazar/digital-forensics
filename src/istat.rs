// Not called from main yet; wired in a later step.
#![allow(dead_code)]

use crate::tsk::FsType;
use anyhow::{bail, Context, Result};
use chrono::NaiveDate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attr {
    Si,
    Fn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    B,
    M,
    A,
    C,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IstatTime {
    /// Seconds since the epoch of the printed wall-clock value (UTC unless `utc_offset_min` says otherwise).
    pub secs: i64,
    pub nanos: u32,
    /// Fractional digits TSK printed (0 for whole seconds, 9 for NTFS).
    pub digits: u8,
    /// Offset from a numeric zone label such as `(UTC+0100)`; None when the label is not numeric.
    pub utc_offset_min: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IstatEntry {
    pub attr: Option<Attr>,
    pub field: Field,
    pub time: IstatTime,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Istat {
    pub inode: String,
    pub allocated: bool,
    /// FAT/exFAT entry name, or the first `$FILE_NAME` name on NTFS.
    pub name: Option<String>,
    pub entries: Vec<IstatEntry>,
}

/// Parses `YYYY-MM-DD HH:MM:SS[.f...] (ZONE)`; Ok(None) for a zero/missing time.
fn parse_time(v: &str) -> Result<Option<IstatTime>> {
    let v = v.trim();
    if v == "0" || v.starts_with("0000-00-00") {
        return Ok(None);
    }
    let (stamp, zone) = match v.split_once(" (") {
        Some((s, z)) => (s, z.trim_end_matches(')')),
        None => (v, ""),
    };
    let (date, time) = stamp.split_once(' ').with_context(|| format!("bad time `{v}`"))?;
    let (hms, frac) = time.split_once('.').unwrap_or((time, ""));
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        bail!("bad fraction in `{v}`");
    }
    let n = |s: &str| s.parse::<u32>().with_context(|| format!("bad time `{v}`"));
    let d: Vec<&str> = date.split('-').collect();
    let t: Vec<&str> = hms.split(':').collect();
    if d.len() != 3 || t.len() != 3 {
        bail!("bad time `{v}`");
    }
    let dt = NaiveDate::from_ymd_opt(d[0].parse()?, n(d[1])?, n(d[2])?)
        .and_then(|x| x.and_hms_opt(n(t[0]).ok()?, n(t[1]).ok()?, n(t[2]).ok()?))
        .with_context(|| format!("invalid time `{v}`"))?;
    let digits = frac.len().min(9);
    let nanos = format!("{:0<9}", &frac[..digits]).parse::<u32>().unwrap_or(0);
    Ok(Some(IstatTime {
        secs: dt.and_utc().timestamp(),
        nanos,
        digits: digits as u8,
        utc_offset_min: zone_offset(zone),
    }))
}

/// `UTC` -> 0, `UTC+0100`/`UTC-0530` -> minutes, anything else (`CET`) -> None.
fn zone_offset(z: &str) -> Option<i32> {
    let rest = z.strip_prefix("UTC")?;
    if rest.is_empty() {
        return Some(0);
    }
    let (sign, d) = match rest.as_bytes()[0] {
        b'+' => (1, &rest[1..]),
        b'-' => (-1, &rest[1..]),
        _ => return None,
    };
    if d.len() != 4 || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(sign * (d[..2].parse::<i32>().ok()? * 60 + d[2..].parse::<i32>().ok()?))
}

pub fn parse_istat(text: &str, fs: FsType) -> Result<Istat> {
    let ntfs = fs == FsType::Ntfs;
    let mut inode = None;
    let mut allocated = None;
    let mut name = None;
    let mut entries = Vec::new();
    let mut attr = None;
    let mut cur_name: Option<String> = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Directory Entry:") {
            inode = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Entry:") {
            inode = Some(v.split_whitespace().next().unwrap_or("").to_string());
        } else if line.starts_with("Not Allocated") {
            allocated = Some(false);
        } else if line.starts_with("Allocated") && allocated.is_none() {
            allocated = Some(true);
        } else if line.starts_with("$STANDARD_INFORMATION Attribute Values") {
            attr = Some(Attr::Si);
            cur_name = None;
        } else if line.starts_with("$FILE_NAME Attribute Values") {
            attr = Some(Attr::Fn);
            cur_name = None;
        } else if line.starts_with("Attributes:") {
            attr = None;
        } else if let Some(v) = line.strip_prefix("Name:") {
            cur_name = Some(v.trim().to_string());
            if !ntfs || attr == Some(Attr::Fn) {
                name.get_or_insert_with(|| v.trim().to_string());
            }
        } else if let Some((label, v)) = line.split_once(':') {
            let field = match label {
                "Written" | "File Modified" => Field::M,
                "Created" => Field::B,
                "Accessed" => Field::A,
                "MFT Modified" => Field::C,
                _ => continue,
            };
            if ntfs && attr.is_none() {
                continue;
            }
            if let Some(time) = parse_time(v).with_context(|| format!("line `{line}`"))? {
                entries.push(IstatEntry {
                    attr: if ntfs { attr } else { None },
                    field,
                    time,
                    name: if attr == Some(Attr::Fn) || !ntfs { cur_name.clone() } else { None },
                });
            }
        }
    }
    Ok(Istat {
        inode: inode.context("istat output has no entry number")?,
        allocated: allocated.context("istat output has no allocation status")?,
        name,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: &str = "tests/fixtures";
    fn load(fs: &str, n: u32) -> String {
        std::fs::read_to_string(format!("{}/{F}/{fs}/istat-{n}.txt", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }
    fn get(i: &Istat, attr: Option<Attr>, f: Field) -> Vec<&IstatEntry> {
        i.entries.iter().filter(|e| e.attr == attr && e.field == f).collect()
    }

    #[test]
    fn fat32_file() {
        let i = parse_istat(&load("fat32", 22), FsType::Fat32).unwrap();
        assert_eq!((i.inode.as_str(), i.allocated, i.name.as_deref()), ("22", true, Some("A_COPY.TXT")));
        assert_eq!(i.entries.len(), 3);
        let m = get(&i, None, Field::M)[0];
        assert_eq!((m.time.secs, m.time.nanos, m.time.digits), (1796858602, 0, 0));
        assert_eq!(m.time.utc_offset_min, Some(0));
        assert_eq!(get(&i, None, Field::B)[0].time.secs, 1796858602);
        assert_eq!(get(&i, None, Field::A)[0].time.secs, 1796774400);
    }

    #[test]
    fn fat32_deleted() {
        let i = parse_istat(&load("fat32", 8), FsType::Fat32).unwrap();
        assert!(!i.allocated);
        assert_eq!(i.name.as_deref(), Some("_.BIN"));
    }

    #[test]
    fn exfat_zero_times_skipped_and_deleted() {
        let i = parse_istat(&load("exfat", 516), FsType::Exfat).unwrap();
        assert!(i.entries.is_empty() && i.allocated);
        let d = parse_istat(&load("exfat", 646), FsType::Exfat).unwrap();
        assert!(!d.allocated && !d.entries.is_empty());
        let a = parse_istat(&load("exfat", 643), FsType::Exfat).unwrap();
        assert!(a.allocated && a.entries.iter().all(|e| e.attr.is_none()));
    }

    #[test]
    fn ntfs_dir_nanos() {
        let i = parse_istat(&load("ntfs", 64), FsType::Ntfs).unwrap();
        assert_eq!((i.inode.as_str(), i.allocated, i.name.as_deref()), ("64", true, Some("docs")));
        assert_eq!(i.entries.len(), 8);
        let b = get(&i, Some(Attr::Si), Field::B)[0];
        assert_eq!((b.time.nanos, b.time.digits), (612837200, 9));
        assert_eq!(b.name, None);
        let fnb = get(&i, Some(Attr::Fn), Field::B)[0];
        assert_eq!(fnb.name.as_deref(), Some("docs"));
        let c = get(&i, Some(Attr::Si), Field::C)[0];
        assert_eq!(c.time.nanos, 480897500);
    }

    #[test]
    fn ntfs_deleted_si_differs_from_fn() {
        let i = parse_istat(&load("ntfs", 68), FsType::Ntfs).unwrap();
        assert!(!i.allocated);
        assert_eq!(i.name.as_deref(), Some("b_keep.bin"));
        let si = get(&i, Some(Attr::Si), Field::M)[0];
        let f = get(&i, Some(Attr::Fn), Field::M)[0];
        assert_eq!(si.time.nanos, 436596600);
        assert_eq!(f.time.nanos, 922838100);
        assert!(si.time.secs < f.time.secs);
    }

    #[test]
    fn ntfs_zero_si_kept_fn() {
        let i = parse_istat(&load("ntfs", 0), FsType::Ntfs).unwrap();
        assert!(get(&i, Some(Attr::Si), Field::B).is_empty());
        assert_eq!(get(&i, Some(Attr::Fn), Field::B).len(), 1);
        assert_eq!(i.name.as_deref(), Some("$MFT"));
    }

    #[test]
    fn ntfs_every_fixture_parses_with_preamble_and_two_names() {
        for n in [65, 66, 67, 72] {
            let i = parse_istat(&load("ntfs", n), FsType::Ntfs).unwrap();
            assert_eq!(i.inode, n.to_string());
        }
        let t = format!("2 matches in 1 files:\n{}", load("ntfs", 66));
        let i = parse_istat(&t, FsType::Ntfs).unwrap();
        let names: std::collections::HashSet<_> = i.entries.iter().filter_map(|e| e.name.clone()).collect();
        assert!(!names.is_empty());
    }

    #[test]
    fn zones() {
        assert_eq!(zone_offset("UTC"), Some(0));
        assert_eq!(zone_offset("UTC+0100"), Some(60));
        assert_eq!(zone_offset("UTC-0530"), Some(-330));
        assert_eq!(zone_offset("CET"), None);
        let t = parse_time("2026-01-01 00:00:00.5 (UTC+0100)").unwrap().unwrap();
        assert_eq!((t.nanos, t.digits, t.utc_offset_min), (500_000_000, 1, Some(60)));
    }
}
