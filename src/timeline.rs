use crate::body::{parse_body, BodyEntry};
use crate::istat::{parse_istat, Istat};
use crate::tsk::{self, FsType};
use anyhow::{bail, Context, Result};
use chrono::DateTime;
use std::{
    collections::{BTreeSet, HashMap},
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// A timestamp: whole seconds plus nanoseconds, no floats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ts {
    pub secs: i64,
    pub nanos: u32,
}

impl Ts {
    pub fn ns(self) -> i128 {
        i128::from(self.secs) * i128::from(SEC) + i128::from(self.nanos)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Attr {
    Si,
    Fn,
}

impl Attr {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Si => "SI",
            Self::Fn => "FN",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    B,
    M,
    A,
    C,
}

impl Field {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::B => "B",
            Self::M => "M",
            Self::A => "A",
            Self::C => "C",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub fs: String,
    pub inode: String,
    pub path: String,
    pub deleted: bool,
    pub attr: Option<Attr>,
    pub field: Field,
    pub ts: Ts,
    pub resolution_ns: u64,
    /// NTFS only, from the istat zone label; body times carry no label, so they stay None.
    pub utc_offset_min: Option<i32>,
    /// `body` or `istat`.
    pub source: String,
    pub flag: Option<String>,
}

const FLAG_MISMATCH: &str = "body_istat_mismatch";
const SEC: u64 = 1_000_000_000;

/// The one precision table: resolution in ns for fields [B, M, A, C]; 0 = field does not exist.
/// FAT32 B is 1 s: TSK adds the whole-second part of ctimeten (fat32 istat-8 Created 23:23:13 vs
/// written 23:23:12) but does not expose centiseconds. M stays 2 s, A 1 day.
/// exFAT B/M are 1 s: the disk has 10 ms and a UTC offset, but TSK 4.15 exposes neither.
const RESOLUTION_NS: [(FsType, [u64; 4]); 3] = [
    (FsType::Fat32, [SEC, 2 * SEC, 86_400 * SEC, 0]),
    (FsType::Exfat, [SEC, SEC, 2 * SEC, 0]),
    (FsType::Ntfs, [100, 100, 100, 100]),
];

fn resolution_ns(fs: FsType, field: Field) -> u64 {
    let (_, row) = RESOLUTION_NS.iter().find(|(f, _)| *f == fs).expect("every fs has a row");
    row[field as usize]
}

fn fs_name(fs: FsType) -> &'static str {
    match fs {
        FsType::Fat32 => "fat32",
        FsType::Exfat => "exfat",
        FsType::Ntfs => "ntfs",
    }
}

/// Merges body entries with per-inode istat output into events sorted by (time, path, field).
///
/// - Zero/empty times produce no event, so metadata files with all-zero times vanish.
/// - FAT/exFAT virtual entries (`$MBR`, `$FAT1`, ..., mode `v/`) are skipped.
/// - exFAT `(deleted-realloc)` names are kept verbatim, deleted=false, no flag: the inode was
///   reallocated, so the row is not a deleted file. Such rows carry zero times in practice.
/// - NTFS alternate-stream rows (`/f:stream`, attr SI) only repeat the file's SI times and are skipped.
/// - istat is matched by MFT/entry number (leading part of the body inode); NTFS `$FILE_NAME`
///   values also need the same name. istat-only rows (e.g. DOS names with no body row) are dropped.
/// - Same whole second: the istat value (with sub-second digits) replaces the body value. Different
///   seconds: both are kept and flagged `body_istat_mismatch`. A value only istat has is added.
pub fn build_events(fs: FsType, body: &[BodyEntry], istats: &[Istat]) -> Vec<Event> {
    let by_inode: HashMap<&str, &Istat> = istats.iter().map(|i| (i.inode.as_str(), i)).collect();
    let ntfs = fs == FsType::Ntfs;
    let mut events = Vec::new();
    for b in body {
        let base = b.name.rsplit('/').next().unwrap_or("");
        if b.mode.starts_with("v/") || (ntfs && b.attr.is_none() && base.contains(':')) {
            continue;
        }
        let attr = ntfs.then(|| b.attr.unwrap_or(Attr::Si));
        let istat = by_inode.get(b.inode.split('-').next().unwrap_or(""));
        // TSK body order is atime|mtime|ctime|crtime; FAT has no ctime.
        let times = [
            (Field::B, b.crtime),
            (Field::M, b.mtime),
            (Field::A, b.atime),
            (Field::C, if ntfs { b.ctime } else { None }),
        ];
        for (field, bt) in times {
            let it = istat.and_then(|i| {
                i.entries.iter().find(|e| {
                    e.attr == attr
                        && e.field == field
                        && (attr != Some(Attr::Fn) || e.name.as_deref() == Some(base))
                })
            });
            let mut push = |ts: Ts, source: &str, offset: Option<i32>, flag: Option<&str>| {
                events.push(Event {
                    fs: fs_name(fs).to_owned(),
                    inode: b.inode.clone(),
                    path: b.name.clone(),
                    deleted: b.deleted,
                    attr,
                    field,
                    ts,
                    resolution_ns: resolution_ns(fs, field),
                    // FAT stores no zone and TSK ignores the exFAT one, so their "(UTC)" label is not evidence.
                    utc_offset_min: if ntfs { offset } else { None },
                    source: source.to_owned(),
                    flag: flag.map(str::to_owned),
                });
            };
            match (bt, it) {
                (Some(bt), Some(it)) => {
                    let its = Ts { secs: it.time.secs, nanos: it.time.nanos };
                    if bt.secs == its.secs {
                        push(its, "istat", it.time.utc_offset_min, None);
                    } else {
                        push(bt, "body", None, Some(FLAG_MISMATCH));
                        push(its, "istat", it.time.utc_offset_min, Some(FLAG_MISMATCH));
                    }
                }
                (Some(bt), None) => push(bt, "body", None, None),
                (None, Some(it)) => {
                    push(Ts { secs: it.time.secs, nanos: it.time.nanos }, "istat", it.time.utc_offset_min, None)
                }
                (None, None) => {}
            }
        }
    }
    events.sort_by(|a, b| {
        (a.ts, &a.path, a.field, a.attr, &a.source).cmp(&(b.ts, &b.path, b.field, b.attr, &b.source))
    });
    events
}

const HEADER: [&str; 11] = [
    "fs", "inode", "path", "deleted", "attr", "field", "time_utc", "resolution_ns", "utc_offset_min", "source", "flag",
];

pub(crate) fn format_ts(ts: Ts) -> Result<String> {
    let dt = DateTime::from_timestamp(ts.secs, ts.nanos).with_context(|| format!("time out of range: {}", ts.secs))?;
    Ok(dt.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string())
}

pub fn write_timeline_csv<W: Write>(events: &[Event], writer: W) -> Result<()> {
    let mut w = csv::Writer::from_writer(writer);
    w.write_record(HEADER)?;
    for e in events {
        w.write_record([
            e.fs.as_str(),
            &e.inode,
            &e.path,
            if e.deleted { "true" } else { "false" },
            e.attr.map_or("", Attr::as_str),
            e.field.as_str(),
            &format_ts(e.ts)?,
            &e.resolution_ns.to_string(),
            &e.utc_offset_min.map(|m| m.to_string()).unwrap_or_default(),
            &e.source,
            e.flag.as_deref().unwrap_or(""),
        ])?;
    }
    w.flush()?;
    Ok(())
}

pub fn read_timeline_csv<R: Read>(reader: R) -> Result<Vec<Event>> {
    let mut r = csv::Reader::from_reader(reader);
    if r.headers()?.iter().ne(HEADER) {
        bail!("unexpected timeline CSV header");
    }
    let mut events = Vec::new();
    for (index, rec) in r.records().enumerate() {
        let rec = rec?;
        let event = parse_row(&rec).with_context(|| format!("timeline row {}", index + 1))?;
        events.push(event);
    }
    Ok(events)
}

fn parse_row(rec: &csv::StringRecord) -> Result<Event> {
    let f = |i: usize| rec.get(i).unwrap_or("");
    let dt = DateTime::parse_from_rfc3339(f(6)).with_context(|| format!("bad time `{}`", f(6)))?;
    Ok(Event {
        fs: f(0).to_owned(),
        inode: f(1).to_owned(),
        path: f(2).to_owned(),
        deleted: match f(3) {
            "true" => true,
            "false" => false,
            v => bail!("bad deleted `{v}`"),
        },
        attr: match f(4) {
            "" => None,
            "SI" => Some(Attr::Si),
            "FN" => Some(Attr::Fn),
            v => bail!("bad attr `{v}`"),
        },
        field: match f(5) {
            "B" => Field::B,
            "M" => Field::M,
            "A" => Field::A,
            "C" => Field::C,
            v => bail!("bad field `{v}`"),
        },
        ts: Ts { secs: dt.timestamp(), nanos: dt.timestamp_subsec_nanos() },
        resolution_ns: f(7).parse().with_context(|| format!("bad resolution `{}`", f(7)))?,
        utc_offset_min: match f(8) {
            "" => None,
            v => Some(v.parse().with_context(|| format!("bad offset `{v}`"))?),
        },
        source: f(9).to_owned(),
        flag: Some(f(10)).filter(|v| !v.is_empty()).map(str::to_owned),
    })
}

/// A bad command line or output location (exit code 2), as opposed to a tool failure (3).
#[derive(Debug)]
pub struct Usage(pub String);

impl fmt::Display for Usage {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Usage {}

/// Distinct inode numbers (first part of `inode-type-id`) that need an istat call.
fn istat_inodes(body: &[BodyEntry]) -> Vec<String> {
    let set: BTreeSet<&str> = body
        .iter()
        .filter(|b| !b.mode.starts_with("v/"))
        .filter(|b| [b.atime, b.mtime, b.ctime, b.crtime].iter().any(Option::is_some))
        .filter_map(|b| b.inode.split('-').next())
        .collect();
    set.into_iter().map(str::to_owned).collect()
}

fn hash_txt(before: &str, after: &str) -> String {
    let result = if before == after { "MATCH" } else { "MISMATCH" };
    format!("before={before}\nafter={after}\nresult={result}\n")
}

/// Output files in one folder that are never overwritten. Shared by `timeline`, `compare` and `diff`.
pub(crate) struct NewFiles {
    out: PathBuf,
    created: Vec<PathBuf>,
}

impl NewFiles {
    /// Refuses when any of `names` already exists in `out`, then creates `out`. Both are exit 2.
    pub(crate) fn new(out: &Path, names: &[&str]) -> Result<Self> {
        // symlink_metadata, not exists(): a dangling symlink counts, so the cleanup never removes it.
        if let Some(path) = names.iter().map(|n| out.join(n)).find(|p| p.symlink_metadata().is_ok()) {
            return Err(Usage(format!("{} already exists; refusing to overwrite", path.display())).into());
        }
        fs::create_dir_all(out).map_err(|e| Usage(format!("cannot create {}: {e}", out.display())))?;
        Ok(Self { out: out.to_owned(), created: Vec::new() })
    }

    pub(crate) fn create(&mut self, name: &str) -> Result<File> {
        let path = self.out.join(name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| Usage(format!("cannot create {}: {e}", path.display())))?;
        self.created.push(path);
        Ok(file)
    }

    /// On error removes only the files this run created; files another run made meanwhile stay.
    pub(crate) fn cleanup_on_err<T>(self, result: Result<T>) -> Result<T> {
        if result.is_err() {
            for path in &self.created {
                let _ = fs::remove_file(path);
            }
        }
        result
    }
}

/// What a finished run found: whether the image hash held and how many istat calls failed.
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub hash_ok: bool,
    pub istat_failed: usize,
    pub istat_total: usize,
}

impl Outcome {
    /// 0 clean, 1 image hash changed (wins), 3 istat failures (sub-second values may be missing).
    pub fn exit_code(&self) -> u8 {
        match (self.hash_ok, self.istat_failed) {
            (false, _) => 1,
            (true, 0) => 0,
            (true, _) => 3,
        }
    }
}

/// Writes `hash.txt` and summarises the run.
fn finish(mut hash_file: File, before: &str, after: &str, istat_failed: usize, istat_total: usize) -> Result<Outcome> {
    hash_file.write_all(hash_txt(before, after).as_bytes())?;
    Ok(Outcome { hash_ok: before == after, istat_failed, istat_total })
}

/// Builds `timeline.csv`, `body.txt` and `hash.txt` in `out`. On failure the files this run
/// created are removed so the next run is not refused.
pub fn run(image: &Path, out: &Path, offset: Option<u64>) -> Result<Outcome> {
    if !fs::metadata(image).is_ok_and(|m| m.is_file()) {
        return Err(Usage(format!("{} is not a regular file", image.display())).into());
    }
    let mut files = NewFiles::new(out, &["timeline.csv", "body.txt", "hash.txt"])?;
    let result = build(image, offset, &mut files);
    files.cleanup_on_err(result)
}

fn build(image: &Path, offset: Option<u64>, files: &mut NewFiles) -> Result<Outcome> {
    let before = crate::sha256(image).with_context(|| format!("cannot hash {}", image.display()))?;

    let img = image.to_string_lossy();
    let offset = tsk::pick_offset(image, offset)?;
    let fs_type = tsk::fs_type(image, offset)?;
    let off = offset.to_string();
    let body_text = tsk::run_tool("fls", &["-r", "-m", "/", "-o", &off, &img])?;
    files.create("body.txt")?.write_all(body_text.as_bytes())?;
    let body = parse_body(&body_text)?;

    let mut istats = Vec::new();
    let inodes = istat_inodes(&body);
    let mut failed = 0;
    for inode in &inodes {
        let parsed = tsk::run_tool("istat", &["-o", &off, &img, inode])
            .and_then(|text| parse_istat(&text, fs_type));
        match parsed {
            Ok(i) => istats.push(i),
            Err(e) => {
                failed += 1;
                eprintln!("dftimeline: warning: istat {inode}: {e:#}");
            }
        }
    }
    eprintln!("istat: {failed} of {} failed", inodes.len());
    let events = build_events(fs_type, &body, &istats);
    write_timeline_csv(&events, files.create("timeline.csv")?)?;

    let after = crate::sha256(image).with_context(|| format!("cannot hash {}", image.display()))?;
    finish(files.create("hash.txt")?, &before, &after, failed, inodes.len())
}

/// Events built from `tests/fixtures/<dir>` (body.txt and every istat-*).
#[cfg(test)]
pub(crate) fn fixture_events(dir: &str, fs: FsType) -> Vec<Event> {
    let root = format!("{}/tests/fixtures/{dir}", env!("CARGO_MANIFEST_DIR"));
    let body = parse_body(&std::fs::read_to_string(format!("{root}/body.txt")).unwrap()).unwrap();
    let istats: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("istat-"))
        .map(|p| parse_istat(&std::fs::read_to_string(p).unwrap(), fs).unwrap())
        .collect();
    build_events(fs, &body, &istats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::istat::{IstatEntry, IstatTime};

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("dftimeline-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn istat_inodes_skip_virtual_zero_and_duplicates() {
        let root = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
        let ntfs = parse_body(&fs::read_to_string(format!("{root}/ntfs/body.txt")).unwrap()).unwrap();
        let inodes = istat_inodes(&ntfs);
        assert!(inodes.contains(&"4".to_owned()));
        assert_eq!(inodes.len(), inodes.iter().collect::<BTreeSet<_>>().len());
        assert!(inodes.iter().all(|i| !i.contains('-')));
        let fat = parse_body(&fs::read_to_string(format!("{root}/fat32/body.txt")).unwrap()).unwrap();
        let skipped: Vec<_> = fat.iter().filter(|b| b.mode.starts_with("v/")).collect();
        let kept = istat_inodes(&fat);
        assert!(skipped.iter().all(|b| !kept.contains(&b.inode)));
    }

    #[test]
    fn hash_txt_matches_fixture_format() {
        let root = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
        let want = fs::read_to_string(format!("{root}/ntfs/hash.txt")).unwrap();
        let hex = want.lines().next().unwrap().strip_prefix("before=").unwrap();
        assert_eq!(hash_txt(hex, hex), want);
        assert!(hash_txt("a", "b").ends_with("result=MISMATCH\n"));
    }

    #[test]
    fn exit_codes_and_mismatch_hash_file() {
        let dir = temp_dir("exit");
        let file = |name: &str| File::create(dir.join(name)).unwrap();
        let ok = finish(file("match.txt"), "a", "a", 0, 5).unwrap();
        assert_eq!((ok.hash_ok, ok.exit_code()), (true, 0));
        let bad = finish(file("mismatch.txt"), "a", "b", 0, 5).unwrap();
        assert_eq!((bad.hash_ok, bad.exit_code()), (false, 1));
        assert!(fs::read_to_string(dir.join("mismatch.txt")).unwrap().ends_with("result=MISMATCH\n"));
        let partial = finish(file("partial.txt"), "a", "a", 2, 5).unwrap();
        assert_eq!((partial.istat_failed, partial.istat_total, partial.exit_code()), (2, 5, 3));
        // A changed image outranks istat failures.
        assert_eq!(Outcome { hash_ok: false, istat_failed: 2, istat_total: 5 }.exit_code(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_run_removes_its_outputs() {
        let dir = temp_dir("cleanup");
        let image = dir.join("img");
        fs::write(&image, vec![0; 1024]).unwrap();
        let out = dir.join("out");
        // An all-zero image gives an unsupported/failed TSK run (or no TSK at all): either way an error.
        assert!(run(&image, &out, Some(0)).is_err());
        assert!(fs::read_dir(&out).unwrap().next().is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn output_path_under_a_regular_file_is_usage() {
        let dir = temp_dir("badout");
        fs::write(dir.join("img"), b"x").unwrap();
        let e = run(&dir.join("img"), &dir.join("img").join("out"), None).unwrap_err();
        assert!(e.downcast_ref::<Usage>().is_some(), "{e:#}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cleanup_keeps_files_another_run_created() {
        let dir = temp_dir("race");
        let mut files = NewFiles::new(&dir, &["a", "b"]).unwrap();
        files.create("a").unwrap();
        fs::write(dir.join("b"), b"other run").unwrap();
        let e = files.create("b").unwrap_err();
        assert!(e.downcast_ref::<Usage>().is_some(), "{e:#}");
        assert!(files.cleanup_on_err(Err::<(), _>(e)).is_err());
        assert!(!dir.join("a").exists());
        assert_eq!(fs::read(dir.join("b")).unwrap(), b"other run");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn run_keeps_a_dangling_symlink_in_the_output_dir() {
        let dir = temp_dir("dangling");
        fs::write(dir.join("img"), b"x").unwrap();
        std::os::unix::fs::symlink("nowhere", dir.join("hash.txt")).unwrap();
        assert!(run(&dir.join("img"), &dir, None).unwrap_err().downcast_ref::<Usage>().is_some());
        assert!(dir.join("hash.txt").symlink_metadata().is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn run_refuses_non_file_and_existing_output() {
        let dir = temp_dir("refuse");
        let e = run(&dir, &dir.join("out"), None).unwrap_err();
        assert!(e.downcast_ref::<Usage>().is_some());
        let image = dir.join("img");
        fs::write(&image, b"x").unwrap();
        let out = dir.join("out");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("hash.txt"), b"keep").unwrap();
        let e = run(&image, &out, None).unwrap_err();
        assert!(e.downcast_ref::<Usage>().is_some());
        assert_eq!(fs::read(out.join("hash.txt")).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }

    fn pick<'a>(ev: &'a [Event], path: &str, attr: Option<Attr>, field: Field) -> Vec<&'a Event> {
        ev.iter().filter(|e| e.path == path && e.attr == attr && e.field == field).collect()
    }

    #[test]
    fn fat32_c_txt() {
        let ev = fixture_events("fat32", FsType::Fat32);
        let m = pick(&ev, "/c.txt", None, Field::M);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].ts, m[0].resolution_ns, m[0].source.as_str()), (Ts { secs: 1796858614, nanos: 0 }, 2_000_000_000, "istat"));
        assert_eq!((m[0].flag.as_deref(), m[0].utc_offset_min, m[0].fs.as_str()), (None, None, "fat32"));
        assert_eq!(pick(&ev, "/c.txt", None, Field::A)[0].resolution_ns, 86_400_000_000_000);
        assert_eq!(pick(&ev, "/c.txt", None, Field::B)[0].resolution_ns, 1_000_000_000);
        assert!(pick(&ev, "/c.txt", None, Field::C).is_empty());
    }

    #[test]
    fn fat32_deleted_and_virtual() {
        let ev = fixture_events("fat32", FsType::Fat32);
        for p in ["/b.bin", "/docs/b_keep.bin"] {
            let rows: Vec<_> = ev.iter().filter(|e| e.path == p).collect();
            assert_eq!(rows.len(), 3);
            assert!(rows.iter().all(|e| e.deleted));
        }
        assert!(!pick(&ev, "/c.txt", None, Field::M)[0].deleted);
        assert!(ev.iter().all(|e| !e.path.starts_with("/$")));
        assert!(ev.iter().all(|e| e.flag.is_none()));
    }

    #[test]
    fn exfat_resolutions_and_empty_metadata() {
        let ev = fixture_events("exfat", FsType::Exfat);
        let get = |f| pick(&ev, "/c.txt", None, f)[0];
        assert_eq!((get(Field::M).ts.secs, get(Field::M).resolution_ns), (1796869616, SEC));
        assert_eq!((get(Field::B).ts.secs, get(Field::B).resolution_ns), (1796869615, SEC));
        assert!(ev.iter().all(|e| e.utc_offset_min.is_none()));
        assert_eq!((get(Field::A).ts.secs, get(Field::A).resolution_ns), (1796869614, 2_000_000_000));
        // Zero-time metadata files, virtual entries and the deleted-realloc row give no events.
        assert!(ev.iter().all(|e| !e.path.starts_with("/$") && !e.path.starts_with("/DFLAB")));
        assert!(ev.iter().filter(|e| e.path == "/docs/b_keep.bin").all(|e| e.deleted));
        assert!(!ev.is_empty());
    }

    #[test]
    fn ntfs_docs_si_subsecond_and_fn() {
        let ev = fixture_events("ntfs", FsType::Ntfs);
        let b = pick(&ev, "/docs", Some(Attr::Si), Field::B);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].ts, b[0].resolution_ns, b[0].source.as_str()), (Ts { secs: 1796864056, nanos: 612_837_200 }, 100, "istat"));
        assert_eq!(b[0].inode, "64-144-2");
        assert_eq!(pick(&ev, "/docs", Some(Attr::Fn), Field::B)[0].ts.secs, 1796864056);
        assert_eq!(pick(&ev, "/docs", Some(Attr::Si), Field::C)[0].ts.nanos, 480_897_500);
        assert!(ev.iter().all(|e| e.attr.is_some() && e.flag.is_none()));
    }

    #[test]
    fn ntfs_deleted_and_streams() {
        let ev = fixture_events("ntfs", FsType::Ntfs);
        for attr in [Attr::Si, Attr::Fn] {
            let m = pick(&ev, "/docs/b_keep.bin", Some(attr), Field::M);
            assert_eq!(m.len(), 1);
            assert!(m[0].deleted);
        }
        assert_eq!(pick(&ev, "/docs/b_keep.bin", Some(Attr::Si), Field::M)[0].ts.nanos, 436_596_600);
        assert_eq!(pick(&ev, "/docs/b_keep.bin", Some(Attr::Fn), Field::M)[0].ts.nanos, 922_838_100);
        // `/$BadClus:$Bad` repeats the $BadClus SI times and is skipped.
        assert!(ev.iter().all(|e| !e.path.contains(':')));
    }

    fn synthetic(body_m: &str, istat_secs: i64) -> Vec<Event> {
        let body = parse_body(&format!("0|/f.txt|7|r/rr|0|0|1|0|{body_m}|0|0")).unwrap();
        let istat = Istat {
            inode: "7".into(),
            allocated: true,
            entries: vec![IstatEntry {
                attr: None,
                field: Field::M,
                time: IstatTime { secs: istat_secs, nanos: 5, utc_offset_min: Some(0) },
                name: None,
            }],
        };
        build_events(FsType::Exfat, &body, &[istat])
    }

    #[test]
    fn istat_replaces_agreeing_body_and_flags_mismatch() {
        let agree = synthetic("100", 100);
        assert_eq!(agree.len(), 1);
        assert_eq!((agree[0].ts, agree[0].source.as_str(), agree[0].flag.as_deref()), (Ts { secs: 100, nanos: 5 }, "istat", None));

        let both = synthetic("100", 200);
        assert_eq!(both.len(), 2);
        assert!(both.iter().all(|e| e.flag.as_deref() == Some("body_istat_mismatch")));
        assert_eq!((both[0].source.as_str(), both[0].ts.secs), ("body", 100));
        assert_eq!((both[1].source.as_str(), both[1].ts.secs), ("istat", 200));

        let only_istat = synthetic("0", 300);
        assert_eq!((only_istat.len(), only_istat[0].source.as_str(), only_istat[0].flag.as_deref()), (1, "istat", None));
    }

    #[test]
    fn csv_round_trip_and_format() {
        for (dir, fs) in [("fat32", FsType::Fat32), ("exfat", FsType::Exfat), ("ntfs", FsType::Ntfs)] {
            let ev = fixture_events(dir, fs);
            assert!(ev.windows(2).all(|w| w[0].ts <= w[1].ts));
            let mut buf = Vec::new();
            write_timeline_csv(&ev, &mut buf).unwrap();
            assert_eq!(read_timeline_csv(&buf[..]).unwrap(), ev);
        }
        let ev = synthetic("0", 300);
        let mut buf = Vec::new();
        write_timeline_csv(&ev, &mut buf).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "fs,inode,path,deleted,attr,field,time_utc,resolution_ns,utc_offset_min,source,flag\n\
             exfat,7,/f.txt,false,,M,1970-01-01T00:05:00.000000005Z,1000000000,,istat,\n"
        );
    }

    #[test]
    fn rejects_bad_csv() {
        assert!(read_timeline_csv("a,b\n".as_bytes()).is_err());
    }
}
