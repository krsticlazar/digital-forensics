// Not called from main yet; the timeline subcommand wires it in a later step.
#![allow(dead_code)]

use anyhow::{bail, Context, Result};

/// A timestamp: whole seconds plus nanoseconds, parsed without floats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ts {
    pub secs: i64,
    pub nanos: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Attr {
    Fn,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BodyEntry {
    pub name: String,
    pub inode: String,
    pub mode: String,
    pub size: u64,
    pub atime: Option<Ts>,
    pub mtime: Option<Ts>,
    pub ctime: Option<Ts>,
    pub crtime: Option<Ts>,
    pub deleted: bool,
    pub attr: Option<Attr>,
}

/// Parses TSK 3.x body lines: `MD5|name|inode|mode|UID|GID|size|atime|mtime|ctime|crtime`.
pub fn parse_body(text: &str) -> Result<Vec<BodyEntry>> {
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let entry = parse_line(line).with_context(|| format!("line {}", index + 1))?;
        entries.push(entry);
    }
    Ok(entries)
}

fn parse_line(line: &str) -> Result<BodyEntry> {
    // The name may contain `|`, so take the fixed fields from both ends.
    let parts: Vec<&str> = line.split('|').collect();
    let n = parts.len();
    if n < 11 {
        bail!("expected at least 11 `|`-separated fields, found {n}");
    }
    let joined = parts[1..n - 9].join("|");
    let [inode, mode, _uid, _gid, size, atime, mtime, ctime, crtime]: [&str; 9] =
        parts[n - 9..].try_into()?;

    let (name, deleted) = match joined.strip_suffix(" (deleted)") {
        Some(stripped) => (stripped, true),
        None => (joined.as_str(), false),
    };
    let (name, attr) = match name.strip_suffix(" ($FILE_NAME)") {
        Some(stripped) => (stripped, Some(Attr::Fn)),
        None => (name, None),
    };

    Ok(BodyEntry {
        name: name.to_owned(),
        inode: inode.to_owned(),
        mode: mode.to_owned(),
        size: size
            .parse()
            .with_context(|| format!("bad size `{size}`"))?,
        atime: parse_ts(atime)?,
        mtime: parse_ts(mtime)?,
        ctime: parse_ts(ctime)?,
        crtime: parse_ts(crtime)?,
        deleted,
        attr,
    })
}

/// Empty or zero means "not set".
fn parse_ts(field: &str) -> Result<Option<Ts>> {
    if field.is_empty() {
        return Ok(None);
    }
    let (whole, frac) = field.split_once('.').unwrap_or((field, ""));
    let secs: i64 = whole
        .parse()
        .with_context(|| format!("bad time `{field}`"))?;
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        bail!("bad time `{field}`");
    }
    // Keep nanosecond precision: truncate extra digits, pad missing ones with zeros.
    let digits: String = frac.chars().chain(std::iter::repeat('0')).take(9).collect();
    let nanos: u32 = digits.parse()?;
    if secs == 0 && nanos == 0 {
        return Ok(None);
    }
    Ok(Some(Ts { secs, nanos }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAT32: &str = include_str!("../tests/fixtures/fat32/body.txt");
    const EXFAT: &str = include_str!("../tests/fixtures/exfat/body.txt");
    const NTFS: &str = include_str!("../tests/fixtures/ntfs/body.txt");

    fn find<'a>(entries: &'a [BodyEntry], name: &str) -> &'a BodyEntry {
        entries.iter().find(|e| e.name == name).unwrap()
    }

    #[test]
    fn parses_fixture_row_counts() {
        assert_eq!(parse_body(FAT32).unwrap().len(), 10);
        assert_eq!(parse_body(EXFAT).unwrap().len(), 13);
        assert_eq!(parse_body(NTFS).unwrap().len(), 54);
    }

    #[test]
    fn marks_deleted_entries() {
        for text in [FAT32, EXFAT] {
            let entries = parse_body(text).unwrap();
            let entry = find(&entries, "/docs/b_keep.bin");
            assert!(entry.deleted);
            assert_eq!(entry.attr, None);
        }
    }

    #[test]
    fn parses_ntfs_file_name_attribute() {
        let entries = parse_body(NTFS).unwrap();
        let entry = find(&entries, "/$AttrDef");
        assert_eq!(entry.attr, Some(Attr::Fn));
        assert_eq!(entry.inode, "4-48-2");
        assert!(!entry.deleted);
    }

    #[test]
    fn keeps_pipe_in_name() {
        let line = "0|/a|b.txt|5-128-1|r/rrwxrwxrwx|0|0|10|1|2|3|4";
        let entries = parse_body(line).unwrap();
        assert_eq!(entries[0].name, "/a|b.txt");
        assert_eq!(entries[0].inode, "5-128-1");
        assert_eq!(entries[0].size, 10);
    }

    #[test]
    fn parses_fractional_times() {
        let line = "0|/f.txt|7|r/rr|0|0|1|123.456|123.4567891|0|5";
        let entry = &parse_body(line).unwrap()[0];
        assert_eq!(entry.atime, Some(Ts { secs: 123, nanos: 456_000_000 }));
        assert_eq!(entry.mtime, Some(Ts { secs: 123, nanos: 456_789_100 }));
        assert_eq!(entry.ctime, None);
        assert_eq!(entry.crtime, Some(Ts { secs: 5, nanos: 0 }));
    }

    #[test]
    fn reports_malformed_line_number() {
        let text = "0|/ok|1|r/rr|0|0|1|1|1|1|1\n\n0|/bad|1";
        let error = parse_body(text).unwrap_err();
        assert!(format!("{error:#}").contains("line 3"));
    }
}
