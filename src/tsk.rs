use anyhow::{bail, Context, Result};
use std::{
    fs::File,
    io::{ErrorKind, Read, Seek, SeekFrom},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsType {
    Fat32,
    Exfat,
    Ntfs,
}

const TOOL_TIMEOUT: Duration = Duration::from_secs(120);

/// Guards against TSK hangs (`fsstat` on unlabelled exFAT). `fls -r` walks the whole file system,
/// so its run time grows with the image and it has no limit.
fn tool_timeout(name: &str) -> Duration {
    if name == "fls" {
        Duration::MAX
    } else {
        TOOL_TIMEOUT
    }
}

/// Runs a TSK tool without a shell and returns (exit code, stdout, stderr).
/// A tool other than `fls` still running after 120 s is killed and reported as an error.
fn run_tool_status(name: &str, args: &[&str]) -> Result<(i32, String, String)> {
    run_tool_timeout(name, args, tool_timeout(name))
}

fn run_tool_timeout(name: &str, args: &[&str], timeout: Duration) -> Result<(i32, String, String)> {
    let mut child = Command::new(name)
        .args(args)
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => anyhow::anyhow!("required tool `{name}` not found in PATH"),
            _ => anyhow::Error::new(e).context(format!("failed to run `{name}`")),
        })?;
    // Drain both pipes on threads so a large output cannot block the tool while we poll.
    fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    }
    let out = drain(child.stdout.take().context("no stdout pipe")?);
    let err = drain(child.stderr.take().context("no stderr pipe")?);
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().with_context(|| format!("failed to wait for `{name}`"))? {
            break status;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "`{name}` timed out after {} s (TSK hang, see docs/tsk-limitations.md)",
                timeout.as_secs()
            );
        }
        thread::sleep(Duration::from_millis(20));
    };
    let Some(code) = status.code() else {
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status).unwrap_or(0);
        #[cfg(not(unix))]
        let signal = 0;
        bail!(
            "`{name}` was killed by signal {signal} (possible crash; for E01 images see docs/tsk-limitations.md section 9, export to raw with ewfexport)"
        );
    };
    let text = |h: thread::JoinHandle<Vec<u8>>| String::from_utf8_lossy(&h.join().unwrap_or_default()).into_owned();
    Ok((code, text(out), text(err)))
}

/// Runs a TSK tool and returns stdout; a non-zero exit is an error carrying stderr.
pub fn run_tool(name: &str, args: &[&str]) -> Result<String> {
    let (code, stdout, stderr) = run_tool_status(name, args)?;
    if code != 0 {
        bail!("`{name}` exited with status {code}: {}", stderr.trim());
    }
    Ok(stdout)
}

/// Start sectors of the data partitions in an `mmls` slot table.
fn data_partitions(mmls: &str) -> Vec<u64> {
    mmls.lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            let (index, slot, start) = (f.next()?, f.next()?, f.next()?);
            // Meta and Unallocated rows have slots "Meta" and "-------".
            if !index.ends_with(':') || slot == "Meta" || slot.starts_with('-') {
                return None;
            }
            start.parse().ok()
        })
        .collect()
}

fn offset_from_mmls(code: i32, stdout: &str, stderr: &str) -> Result<u64> {
    if code != 0 {
        // An unpartitioned image is a filesystem at sector 0 (TSK 4.15 prints nothing, older
        // versions "Cannot determine ..."); any other failure is real.
        if stderr.trim().is_empty() || stderr.starts_with("Cannot determine") {
            return Ok(0);
        }
        bail!("`mmls` exited with status {code}: {}", stderr.trim());
    }
    match data_partitions(stdout)[..] {
        [] => bail!("mmls lists no data partition; pass --offset"),
        [start] => Ok(start),
        _ => bail!("image has several partitions; pass --offset SECTORS"),
    }
}

pub fn pick_offset(image: &Path, forced: Option<u64>) -> Result<u64> {
    if let Some(offset) = forced {
        return Ok(offset);
    }
    let (code, stdout, stderr) = run_tool_status("mmls", &[&image.to_string_lossy()])?;
    offset_from_mmls(code, &stdout, &stderr)
}

fn parse_fs_type(fsstat: &str) -> Result<FsType> {
    let name = fsstat
        .lines()
        .find_map(|l| l.strip_prefix("File System Type:"))
        .map(str::trim)
        .context("fsstat output has no `File System Type:` line")?;
    match name {
        "FAT32" => Ok(FsType::Fat32),
        "exFAT" => Ok(FsType::Exfat),
        "NTFS" => Ok(FsType::Ntfs),
        other => bail!("unsupported file system `{other}`; only FAT32, exFAT and NTFS"),
    }
}

/// Detects the file system from a boot sector (read-only). FAT12/16 and unknown layouts give None.
fn detect_fs(sector: &[u8]) -> Option<FsType> {
    let at = |from: usize, want: &[u8]| sector.get(from..from + want.len()) == Some(want);
    if at(3, b"EXFAT   ") {
        Some(FsType::Exfat)
    } else if at(3, b"NTFS    ") {
        Some(FsType::Ntfs)
    } else if at(82, b"FAT32   ") && at(22, &[0, 0]) {
        Some(FsType::Fat32)
    } else {
        None
    }
}

/// TSK's `-o` offset is in 512-byte sectors by default, so the boot sector is read at offset * 512.
fn read_boot_sector(image: &Path, offset: u64) -> std::io::Result<[u8; 512]> {
    let mut file = File::open(image)?;
    file.seek(SeekFrom::Start(offset.saturating_mul(512)))?;
    let mut sector = [0; 512];
    file.read_exact(&mut sector)?;
    Ok(sector)
}

/// `fsstat` hangs on unlabelled exFAT (TSK 4.15), so the boot sector decides first; `fsstat`
/// stays as the fallback for anything else (and errors for unsupported types).
pub fn fs_type(image: &Path, offset: u64) -> Result<FsType> {
    if let Some(fs) = read_boot_sector(image, offset).ok().as_ref().and_then(|s| detect_fs(s)) {
        return Ok(fs);
    }
    let offset = offset.to_string();
    parse_fs_type(&run_tool("fsstat", &["-o", &offset, &image.to_string_lossy()])?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPT_ONE: &str = "GUID Partition Table (EFI)
Offset Sector: 0
Units are in 512-byte sectors

      Slot      Start        End          Length       Description
000:  Meta      0000000000   0000000000   0000000001   Safety Table
001:  -------   0000000000   0000002047   0000002048   Unallocated
002:  Meta      0000000001   0000000001   0000000001   GPT Header
003:  Meta      0000000002   0000000033   0000000032   Partition Table
004:  000       0000002048   0000206847   0000204800   Basic data partition
";
    const DOS_ONE: &str = "DOS Partition Table
Offset Sector: 0
Units are in 512-byte sectors

      Slot      Start        End          Length       Description
000:  Meta      0000000000   0000000000   0000000001   Primary Table (#0)
001:  -------   0000000000   0000002047   0000002048   Unallocated
002:  000:000   0000002048   0000206847   0000204800   NTFS / exFAT (0x07)
003:  -------   0000206848   0000208895   0000002048   Unallocated
";
    const DOS_TWO: &str = "DOS Partition Table
Offset Sector: 0
Units are in 512-byte sectors

      Slot      Start        End          Length       Description
000:  Meta      0000000000   0000000000   0000000001   Primary Table (#0)
001:  -------   0000000000   0000002047   0000002048   Unallocated
002:  000:000   0000002048   0000206847   0000204800   NTFS / exFAT (0x07)
003:  000:001   0000206848   0000411647   0000204800   Win95 FAT32 (0x0c)
";

    #[test]
    fn unpartitioned_image_uses_offset_zero() {
        assert_eq!(
            offset_from_mmls(1, "", "Cannot determine file system type\n").unwrap(),
            0
        );
        assert_eq!(offset_from_mmls(1, "", "").unwrap(), 0);
        assert!(offset_from_mmls(1, "", "Error stat(ing) image file").is_err());
    }

    #[test]
    fn one_partition_gives_its_start() {
        assert_eq!(offset_from_mmls(0, DOS_ONE, "").unwrap(), 2048);
    }

    #[test]
    fn gpt_data_partition_is_found() {
        assert_eq!(offset_from_mmls(0, GPT_ONE, "").unwrap(), 2048);
    }

    #[test]
    fn two_partitions_require_offset() {
        let error = offset_from_mmls(0, DOS_TWO, "").unwrap_err();
        assert!(error.to_string().contains("--offset"));
    }

    #[test]
    fn forced_offset_skips_mmls() {
        assert_eq!(pick_offset(Path::new("/nonexistent"), Some(7)).unwrap(), 7);
    }

    #[test]
    fn fixtures_parse() {
        for (text, want) in [
            (include_str!("../tests/fixtures/fat32/fsstat.txt"), FsType::Fat32),
            (include_str!("../tests/fixtures/exfat/fsstat.txt"), FsType::Exfat),
            (include_str!("../tests/fixtures/ntfs/fsstat.txt"), FsType::Ntfs),
        ] {
            assert_eq!(parse_fs_type(text).unwrap(), want);
        }
    }

    #[cfg(unix)]
    #[test]
    fn hung_tool_is_killed() {
        let error = run_tool_timeout("sleep", &["30"], Duration::from_secs(1)).unwrap_err();
        assert!(error.to_string().contains("`sleep` timed out after 1 s"));
        let (code, out, _) = run_tool_timeout("echo", &["hi"], Duration::from_secs(5)).unwrap();
        assert_eq!((code, out.as_str()), (0, "hi\n"));
    }

    #[test]
    fn only_fls_runs_without_limit() {
        assert_eq!(tool_timeout("fls"), Duration::MAX);
        for name in ["mmls", "fsstat", "istat"] {
            assert_eq!(tool_timeout(name), TOOL_TIMEOUT);
        }
    }

    #[cfg(unix)]
    #[test]
    fn tool_killed_by_signal_is_an_error() {
        let error = run_tool_timeout("sh", &["-c", "kill -SEGV $$"], Duration::from_secs(5)).unwrap_err();
        assert!(error.to_string().contains("`sh` was killed by signal 11"), "{error}");
    }

    fn sector(at: usize, text: &[u8]) -> [u8; 512] {
        let mut s = [0; 512];
        s[at..at + text.len()].copy_from_slice(text);
        s
    }

    #[test]
    fn boot_sector_detection() {
        assert_eq!(detect_fs(&sector(3, b"EXFAT   ")), Some(FsType::Exfat));
        assert_eq!(detect_fs(&sector(3, b"NTFS    ")), Some(FsType::Ntfs));
        assert_eq!(detect_fs(&sector(82, b"FAT32   ")), Some(FsType::Fat32));
        // FAT32 label with a non-zero 16-bit sectors-per-FAT is not FAT32.
        let mut fat16 = sector(82, b"FAT32   ");
        fat16[22] = 1;
        assert_eq!(detect_fs(&fat16), None);
        assert_eq!(detect_fs(&sector(54, b"FAT16   ")), None);
        assert_eq!(detect_fs(&[0; 512]), None);
        assert_eq!(detect_fs(&[0; 10]), None);
    }

    #[test]
    fn fs_type_reads_boot_sector_at_offset() {
        let path = std::env::temp_dir().join(format!("dftimeline-boot-{}", std::process::id()));
        let mut data = vec![0; 1024];
        data[512..1024].copy_from_slice(&sector(3, b"EXFAT   "));
        std::fs::write(&path, data).unwrap();
        assert_eq!(fs_type(&path, 1).unwrap(), FsType::Exfat);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn fat16_is_rejected() {
        assert!(parse_fs_type("File System Type: FAT16\n").is_err());
    }
}
