//! Golden test: every classified row on the fixtures equals the hand-derived `expected_rows*.csv`.
use crate::{
    body::parse_body,
    compare::{classify, read_groundtruth},
    istat::parse_istat,
    timeline::build_events,
    tsk::FsType,
};
use std::collections::BTreeMap;

fn root(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// Sorted `seq,role,field,class,delta_ms` lines produced by the classifier.
fn rows(name: &str, fs: FsType, gt_file: &str) -> Vec<String> {
    let root = root(name);
    let body = parse_body(&std::fs::read_to_string(format!("{root}/body.txt")).unwrap()).unwrap();
    let istats: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("istat-"))
        .map(|p| parse_istat(&std::fs::read_to_string(p).unwrap(), fs).unwrap())
        .collect();
    let events = build_events(fs, &body, &istats);
    let gt = read_groundtruth(std::fs::File::open(format!("{root}/{gt_file}")).unwrap()).unwrap();
    let mut v: Vec<(u32, String)> = classify(&gt, &events, name)
        .into_iter()
        .map(|c| {
            let line = format!(
                "{},{},{:?},{},{}",
                c.seq,
                c.role,
                c.field,
                c.class.as_str(),
                c.delta_ms.map(|d| d.to_string()).unwrap_or_default()
            );
            (c.seq, line)
        })
        .collect();
    v.sort();
    v.into_iter().map(|(_, l)| l).collect()
}

fn want(csv: &str) -> Vec<String> {
    let mut v: Vec<(u32, String)> =
        csv.lines().skip(1).map(|l| (l.split(',').next().unwrap().parse().unwrap(), l.to_owned())).collect();
    v.sort();
    v.into_iter().map(|(_, l)| l).collect()
}

fn assert_rows(got: Vec<String>, want: Vec<String>) {
    let missing: Vec<_> = want.iter().filter(|l| !got.contains(l)).collect();
    let extra: Vec<_> = got.iter().filter(|l| !want.contains(l)).collect();
    assert!(got == want, "rows differ\n  expected but not produced: {missing:#?}\n  produced but not expected: {extra:#?}");
}

fn counts(csv: &str) -> BTreeMap<String, usize> {
    let mut m: BTreeMap<String, usize> =
        ["match", "coarse", "differs", "missing"].iter().map(|c| (c.to_string(), 0)).collect();
    for l in csv.lines().skip(1) {
        *m.get_mut(l.split(',').nth(3).unwrap()).unwrap() += 1;
    }
    m
}

fn summary(csv: &str) -> BTreeMap<String, usize> {
    csv.lines().skip(1).map(|l| {
        let (c, n) = l.split_once(',').unwrap();
        (c.to_owned(), n.parse().unwrap())
    }).collect()
}

macro_rules! golden {
    ($test:ident, $name:literal, $fs:expr) => {
        #[test]
        fn $test() {
            let rows_csv = include_str!(concat!("../tests/fixtures/", $name, "/expected_rows.csv"));
            assert_rows(rows($name, $fs, "groundtruth.csv"), want(rows_csv));
            // The hand-written summary must agree with the hand-written rows.
            let sum = include_str!(concat!("../tests/fixtures/", $name, "/expected_summary.csv"));
            assert_eq!(counts(rows_csv), summary(sum));
        }
    };
}

golden!(fat32_rows_match_hand_derivation, "fat32", FsType::Fat32);
golden!(exfat_rows_match_hand_derivation, "exfat", FsType::Exfat);
golden!(ntfs_rows_match_hand_derivation, "ntfs", FsType::Ntfs);

#[test]
fn fat32_shifted_window_is_differs_with_exact_delta() {
    let csv = include_str!("../tests/fixtures/fat32/expected_rows_shifted.csv");
    assert_rows(rows("fat32", FsType::Fat32, "groundtruth_shifted.csv"), want(csv));
}
