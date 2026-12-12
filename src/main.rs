mod body;
mod compare;
mod diff;
#[cfg(test)]
mod golden;
mod istat;
mod report;
mod timeline;
mod tsk;

use anyhow::Result;
use clap::{Parser, Subcommand};
use report::ReportRow;
use sha2::{Digest, Sha256};
use timeline::{Attr, Event};
use std::{
    fs::{self, canonicalize, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(name = "dftimeline")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Hash {
        image: PathBuf,
        #[arg(long)]
        check: Option<PathBuf>,
    },
    Timeline {
        image: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        offset: Option<u64>,
    },
    Compare {
        timeline_csv: PathBuf,
        groundtruth_csv: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Diff {
        timeline_a: PathBuf,
        timeline_b: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
}

pub(crate) fn sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn check_file(check: &Path, image: &Path, digest: &str) -> io::Result<bool> {
    let canonical_image = canonicalize(image)?;
    let reader = BufReader::new(File::open(check)?);
    for line in reader.lines() {
        let line = line?;
        let Some((expected, entry)) = line.split_once(' ') else {
            continue;
        };
        let Some(path) = entry.strip_prefix([' ', '*']) else {
            continue;
        };
        if canonicalize(path).is_ok_and(|path| path == canonical_image) {
            return Ok(expected.eq_ignore_ascii_case(digest));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("{}: no checksum entry in {}", image.display(), check.display()),
    ))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Hash { image, check } => match sha256(&image) {
            Ok(digest) => {
                println!("{digest}  {}", image.display());
                if let Some(check) = check {
                    match check_file(&check, &image, &digest) {
                        Ok(true) => ExitCode::SUCCESS,
                        Ok(false) => {
                            eprintln!("{}: FAILED", image.display());
                            ExitCode::from(1)
                        }
                        Err(error) => {
                            eprintln!("dftimeline: {error}");
                            ExitCode::from(2)
                        }
                    }
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(error) => {
                eprintln!("dftimeline: {error}");
                ExitCode::from(2)
            }
        },
        Command::Timeline { image, out, offset } => match timeline::run(&image, &out, offset) {
            Ok(outcome) => {
                if !outcome.hash_ok {
                    eprintln!("dftimeline: image hash changed during the run (see hash.txt)");
                } else if outcome.istat_failed > 0 {
                    eprintln!(
                        "dftimeline: {} of {} istat calls failed; outputs written but sub-second values may be missing",
                        outcome.istat_failed, outcome.istat_total
                    );
                }
                ExitCode::from(outcome.exit_code())
            }
            Err(error) => exit(Err(error)),
        },
        Command::Compare { timeline_csv, groundtruth_csv, out } => match compare(&timeline_csv, &groundtruth_csv, &out) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => {
                eprintln!("dftimeline: sibling hash.txt reports result=MISMATCH: the image changed during the run");
                ExitCode::from(1)
            }
            Err(error) => exit(Err(error)),
        },
        Command::Diff { timeline_a, timeline_b, out } => exit(diff(&timeline_a, &timeline_b, &out)),
    }
}

/// 0 on success, 2 for bad input or output location, 3 for any other failure.
fn exit(result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dftimeline: {error:#}");
            ExitCode::from(if error.is::<timeline::Usage>() { 2 } else { 3 })
        }
    }
}

fn usage(path: &Path, error: impl std::fmt::Display) -> anyhow::Error {
    timeline::Usage(format!("{}: {error:#}", path.display())).into()
}

/// Events of one `timeline.csv` and the single file system they come from.
fn read_events(path: &Path) -> Result<(Vec<Event>, String)> {
    let file = File::open(path).map_err(|e| usage(path, e))?;
    let events = timeline::read_timeline_csv(file).map_err(|e| usage(path, e))?;
    let fs = events.first().map(|e| e.fs.clone()).ok_or_else(|| usage(path, "no events"))?;
    if events.iter().any(|e| e.fs != fs) {
        return Err(usage(path, "events from more than one file system"));
    }
    Ok((events, fs))
}

/// Writes every file into `out`, refusing to overwrite; a failed run removes only the files it created.
fn write_new(out: &Path, files: &[(&str, Vec<u8>)]) -> Result<()> {
    let names = files.iter().map(|(name, _)| *name).collect::<Vec<_>>();
    let mut new = timeline::NewFiles::new(out, &names)?;
    let result: Result<()> = files.iter().try_for_each(|(name, bytes)| Ok(new.create(name)?.write_all(bytes)?));
    new.cleanup_on_err(result)
}

fn report_files(rows: &[ReportRow], hash: Option<&str>) -> Result<Vec<(&'static str, Vec<u8>)>> {
    let (mut csv, mut md) = (Vec::new(), Vec::new());
    report::write_report_csv(rows, &mut csv)?;
    report::write_report_md(rows, hash, &mut md)?;
    Ok(vec![("report.csv", csv), ("report.md", md)])
}

/// Writes the compare report; returns false when the sibling `hash.txt` says `result=MISMATCH`.
fn compare(timeline_csv: &Path, groundtruth_csv: &Path, out: &Path) -> Result<bool> {
    let (events, fs_name) = read_events(timeline_csv)?;
    let gt = File::open(groundtruth_csv)
        .map_err(anyhow::Error::from)
        .and_then(compare::read_groundtruth)
        .map_err(|e| usage(groundtruth_csv, e))?;
    let rows = compare::classify(&gt, &events, &fs_name)
        .iter()
        .map(|c| {
            Ok(ReportRow {
                fs: fs_name.clone(),
                kind: "compare".into(),
                seq: Some(c.seq),
                op: format!("{}/{}", c.op, c.role),
                path: c.path.clone(),
                field: c.field.as_str().into(),
                class: c.class.as_str().into(),
                delta_ms: c.delta_ms,
                recovered: c.recovered,
                resolution_ns: c.resolution_ns,
                time: diff::csv_time(c.event_time)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let hash_path = timeline_csv.with_file_name("hash.txt");
    let hash = fs::read_to_string(&hash_path).ok();
    if hash.is_none() {
        eprintln!("dftimeline: no hash.txt next to the timeline, integrity not shown");
    }
    let intact = !hash.as_deref().is_some_and(|h| h.lines().any(|l| l.trim() == "result=MISMATCH"));
    let mut files = report_files(&rows, hash.as_deref())?;
    // With --out set to the timeline folder, the hash.txt already there is the one the report embeds.
    let in_place = canonicalize(&hash_path).is_ok_and(|p| canonicalize(out.join("hash.txt")).is_ok_and(|q| q == p));
    if let Some(hash) = hash.filter(|_| !in_place) {
        files.push(("hash.txt", hash.into_bytes()));
    }
    write_new(out, &files)?;
    Ok(intact)
}

fn diff(timeline_a: &Path, timeline_b: &Path, out: &Path) -> Result<()> {
    let (a, fs_a) = read_events(timeline_a)?;
    let (b, fs_b) = read_events(timeline_b)?;
    let diffs = diff::diff_events(&a, &b);
    let label = format!("{fs_a}-vs-{fs_b}");
    let rows = diffs
        .iter()
        .map(|d| {
            Ok(ReportRow {
                fs: label.clone(),
                kind: "diff".into(),
                seq: None,
                op: d.attr.map_or("", Attr::as_str).into(),
                path: d.path.clone(),
                field: d.field.as_str().into(),
                class: d.class.as_str().into(),
                delta_ms: d.delta_ms(),
                recovered: None,
                resolution_ns: d.resolution_ns,
                time: diff::csv_time(d.b.or(d.a))?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut files = report_files(&rows, None)?;
    let mut diff_csv = Vec::new();
    diff::write_diff_csv(&diffs, &mut diff_csv)?;
    files.push(("diff.csv", diff_csv));
    write_new(out, &files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn fixture(name: &str, contents: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "dftimeline-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn hashes_known_bytes() {
        let image = fixture("known", b"abc");
        assert_eq!(
            sha256(&image).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        fs::remove_file(image).unwrap();
    }

    #[test]
    fn checksum_mismatch_fails() {
        let image = fixture("image", b"abc");
        let check = fixture(
            "check",
            format!("{}  {}\n", "0".repeat(64), image.display()).as_bytes(),
        );
        assert!(!check_file(&check, &image, &sha256(&image).unwrap()).unwrap());
        fs::remove_file(image).unwrap();
        fs::remove_file(check).unwrap();
    }

    #[test]
    fn uppercase_checksum_matches() {
        let image = fixture("image", b"abc");
        let digest = sha256(&image).unwrap();
        let check = fixture(
            "check",
            format!("{}  {}\n", digest.to_uppercase(), image.display()).as_bytes(),
        );
        assert!(check_file(&check, &image, &digest).unwrap());
        fs::remove_file(image).unwrap();
        fs::remove_file(check).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn binary_checksum_matches_image_alias() {
        let image = fixture("image with spaces", b"abc");
        let alias = image.with_extension("alias");
        std::os::unix::fs::symlink(&image, &alias).unwrap();
        let digest = sha256(&image).unwrap();
        let check = fixture(
            "check",
            format!("{digest} *{}\n", image.display()).as_bytes(),
        );
        assert!(check_file(&check, &alias, &digest).unwrap());
        fs::remove_file(alias).unwrap();
        fs::remove_file(image).unwrap();
        fs::remove_file(check).unwrap();
    }

    #[test]
    fn missing_checksum_entry_is_an_error() {
        let image = fixture("image", b"abc");
        let other = fixture("other", b"abc");
        let digest = sha256(&image).unwrap();
        let check = fixture(
            "check",
            format!("{digest}  {}\n", other.display()).as_bytes(),
        );
        let error = check_file(&check, &image, &digest).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("no checksum entry"));
        fs::remove_file(image).unwrap();
        fs::remove_file(other).unwrap();
        fs::remove_file(check).unwrap();
    }

    fn fixtures(name: &str) -> String {
        format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// Writes the fixture's timeline.csv (plus hash.txt) into a fresh temp dir.
    fn timeline_dir(name: &str, fs_type: tsk::FsType) -> PathBuf {
        let root = fixtures(name);
        let events = timeline::fixture_events(name, fs_type);
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dftimeline-wire-{name}-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        timeline::write_timeline_csv(&events, File::create(dir.join("timeline.csv")).unwrap()).unwrap();
        fs::copy(format!("{root}/hash.txt"), dir.join("hash.txt")).unwrap();
        dir
    }

    fn csv_rows(path: PathBuf) -> usize {
        csv::Reader::from_path(path).unwrap().records().count()
    }

    #[test]
    fn compare_pipeline_writes_report_and_refuses_overwrite() {
        let dir = timeline_dir("fat32", tsk::FsType::Fat32);
        let gt_path = PathBuf::from(fixtures("fat32")).join("groundtruth.csv");
        let out = dir.join("out");
        assert!(compare(&dir.join("timeline.csv"), &gt_path, &out).unwrap());

        let (events, fs_name) = read_events(&dir.join("timeline.csv")).unwrap();
        let gt = compare::read_groundtruth(File::open(&gt_path).unwrap()).unwrap();
        let classified = compare::classify(&gt, &events, &fs_name);
        assert!(!classified.is_empty());
        assert_eq!(csv_rows(out.join("report.csv")), classified.len());
        let md = fs::read_to_string(out.join("report.md")).unwrap();
        assert!(md.contains("## Summary"));
        let hash = fs::read_to_string(dir.join("hash.txt")).unwrap();
        assert!(md.contains(&format!("```\n{}\n```", hash.trim_end())));
        assert_eq!(fs::read_to_string(out.join("hash.txt")).unwrap(), hash);

        let error = compare(&dir.join("timeline.csv"), &gt_path, &out).unwrap_err();
        assert!(error.is::<timeline::Usage>());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn compare_writes_into_the_timeline_folder() {
        let dir = timeline_dir("fat32", tsk::FsType::Fat32);
        let gt_path = PathBuf::from(fixtures("fat32")).join("groundtruth.csv");
        let hash = fs::read_to_string(dir.join("hash.txt")).unwrap();
        assert!(compare(&dir.join("timeline.csv"), &gt_path, &dir).unwrap());
        assert_eq!(fs::read_to_string(dir.join("hash.txt")).unwrap(), hash);
        assert!(fs::read_to_string(dir.join("report.md")).unwrap().contains(hash.trim_end()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn compare_flags_hash_mismatch_after_writing_report() {
        let dir = timeline_dir("fat32", tsk::FsType::Fat32);
        let gt_path = PathBuf::from(fixtures("fat32")).join("groundtruth.csv");
        let hash = fs::read_to_string(dir.join("hash.txt")).unwrap().replace("result=MATCH", "result=MISMATCH");
        fs::write(dir.join("hash.txt"), hash).unwrap();
        let out = dir.join("out");
        assert!(!compare(&dir.join("timeline.csv"), &gt_path, &out).unwrap());
        assert!(out.join("report.csv").exists());
        // Absent hash.txt: still a success (warning only), report says "not provided".
        fs::remove_file(dir.join("hash.txt")).unwrap();
        let out2 = dir.join("out2");
        assert!(compare(&dir.join("timeline.csv"), &gt_path, &out2).unwrap());
        assert!(fs::read_to_string(out2.join("report.md")).unwrap().contains("not provided"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn compare_rejects_empty_and_mixed_timelines() {
        let dir = timeline_dir("fat32", tsk::FsType::Fat32);
        let csv = fs::read_to_string(dir.join("timeline.csv")).unwrap();
        let header = csv.lines().next().unwrap();
        fs::write(dir.join("empty.csv"), format!("{header}\n")).unwrap();
        let line = csv.lines().nth(1).unwrap().replacen("fat32", "ntfs", 1);
        fs::write(dir.join("mixed.csv"), format!("{csv}{line}\n")).unwrap();
        for name in ["empty.csv", "mixed.csv"] {
            assert!(read_events(&dir.join(name)).unwrap_err().is::<timeline::Usage>(), "{name}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn diff_pipeline_writes_report_and_refuses_overwrite() {
        let a = timeline_dir("fat32", tsk::FsType::Fat32);
        let b = timeline_dir("exfat", tsk::FsType::Exfat);
        let out = a.join("out");
        diff(&a.join("timeline.csv"), &b.join("timeline.csv"), &out).unwrap();

        let (ea, _) = read_events(&a.join("timeline.csv")).unwrap();
        let (eb, _) = read_events(&b.join("timeline.csv")).unwrap();
        let rows = diff::diff_events(&ea, &eb).len();
        assert!(rows > 0);
        assert_eq!(csv_rows(out.join("report.csv")), rows);
        assert_eq!(csv_rows(out.join("diff.csv")), rows);
        let md = fs::read_to_string(out.join("report.md")).unwrap();
        assert!(md.contains("| fat32-vs-exfat |"));
        assert!(md.contains("not provided"));
        // only_a rows take their time from timeline A.
        let report = csv::Reader::from_path(out.join("report.csv")).unwrap().into_records().map(Result::unwrap);
        let only_a: Vec<_> = report.filter(|r| &r[6] == "only_a").collect();
        assert!(!only_a.is_empty());
        assert!(only_a.iter().all(|r| !r[10].is_empty()));

        let error = diff(&a.join("timeline.csv"), &b.join("timeline.csv"), &out).unwrap_err();
        assert!(error.is::<timeline::Usage>());
        fs::remove_dir_all(a).unwrap();
        fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn report_output_under_a_regular_file_is_usage() {
        let file = fixture("plain", b"x");
        let error = write_new(&file.join("out"), &[("report.csv", Vec::new())]).unwrap_err();
        assert!(error.is::<timeline::Usage>(), "{error:#}");
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn parses_each_subcommand() {
        for args in [
            vec!["dftimeline", "hash", "image.dd"],
            vec!["dftimeline", "timeline", "image.dd", "--out", "out", "--offset", "1"],
            vec!["dftimeline", "compare", "timeline.csv", "gt.csv", "--out", "out"],
            vec!["dftimeline", "diff", "one.csv", "two.csv", "--out", "out"],
        ] {
            Cli::try_parse_from(args).unwrap();
        }
    }
}
