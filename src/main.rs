use clap::{Parser, Subcommand};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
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

fn sha256(path: &Path) -> io::Result<String> {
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
    let reader = BufReader::new(File::open(check)?);
    for line in reader.lines() {
        let line = line?;
        let Some((expected, path)) = line.split_once("  ") else {
            continue;
        };
        if Path::new(path) == image {
            return Ok(expected == digest);
        }
    }
    Ok(false)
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
        _ => {
            eprintln!("not implemented");
            ExitCode::from(2)
        }
    }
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
