use anyhow::{bail, Context, Result};
use std::{io::ErrorKind, path::Path, process::Command};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsType {
    Fat32,
    Exfat,
    Ntfs,
}

/// Runs a TSK tool without a shell and returns (exit code, stdout, stderr).
pub fn run_tool_status(name: &str, args: &[&str]) -> Result<(i32, String, String)> {
    let output = Command::new(name)
        .args(args)
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => anyhow::anyhow!("required tool `{name}` not found in PATH"),
            _ => anyhow::Error::new(e).context(format!("failed to run `{name}`")),
        })?;
    Ok((
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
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

pub fn fs_type(image: &Path, offset: u64) -> Result<FsType> {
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

    #[test]
    fn fat16_is_rejected() {
        assert!(parse_fs_type("File System Type: FAT16\n").is_err());
    }
}
