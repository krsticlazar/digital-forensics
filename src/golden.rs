//! Golden test: classifier counts on the fixtures equal the hand-derived `expected_summary.csv`.
use crate::{
    body::parse_body,
    compare::{classify, read_groundtruth},
    istat::parse_istat,
    timeline::build_events,
    tsk::FsType,
};
use std::collections::BTreeMap;

fn counts(name: &str, fs: FsType) -> BTreeMap<String, usize> {
    let root = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let body = parse_body(&std::fs::read_to_string(format!("{root}/body.txt")).unwrap()).unwrap();
    let istats: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("istat-"))
        .map(|p| parse_istat(&std::fs::read_to_string(p).unwrap(), fs).unwrap())
        .collect();
    let events = build_events(fs, &body, &istats);
    let gt = read_groundtruth(std::fs::File::open(format!("{root}/groundtruth.csv")).unwrap()).unwrap();
    let mut m: BTreeMap<String, usize> =
        ["match", "coarse", "differs", "missing"].iter().map(|c| (c.to_string(), 0)).collect();
    for c in classify(&gt, &events, name) {
        *m.get_mut(&format!("{:?}", c.class).to_lowercase()).unwrap() += 1;
    }
    m
}

fn expected(csv: &str) -> BTreeMap<String, usize> {
    csv.lines().skip(1).map(|l| {
        let (c, n) = l.split_once(',').unwrap();
        (c.to_owned(), n.parse().unwrap())
    }).collect()
}

#[test]
fn fat32_matches_hand_derived_summary() {
    let want = expected(include_str!("../tests/fixtures/fat32/expected_summary.csv"));
    assert_eq!(counts("fat32", FsType::Fat32), want);
}

#[test]
fn exfat_matches_hand_derived_summary() {
    let want = expected(include_str!("../tests/fixtures/exfat/expected_summary.csv"));
    assert_eq!(counts("exfat", FsType::Exfat), want);
}

#[test]
fn ntfs_matches_hand_derived_summary() {
    let want = expected(include_str!("../tests/fixtures/ntfs/expected_summary.csv"));
    assert_eq!(counts("ntfs", FsType::Ntfs), want);
}
