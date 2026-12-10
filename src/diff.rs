//! Compare image timelines at their shared timestamp resolution.

use crate::timeline::{Attr, Event, Field, Ts};
use chrono::{DateTime, SecondsFormat};
use std::{
    collections::BTreeMap,
    io::{self, Write},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffClass {
    Same,
    Changed,
    OnlyA,
    OnlyB,
}

impl DiffClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Changed => "changed",
            Self::OnlyA => "only_a",
            Self::OnlyB => "only_b",
        }
    }
}

#[derive(Debug)]
pub struct DiffRow {
    pub path: String,
    pub attr: Option<Attr>,
    pub field: Field,
    pub class: DiffClass,
    pub a: Option<Ts>,
    pub b: Option<Ts>,
    pub delta_ns: Option<i128>,
    pub resolution_ns: u64,
}

fn timestamp_ns(ts: Ts) -> i128 {
    i128::from(ts.secs) * 1_000_000_000 + i128::from(ts.nanos)
}

pub fn diff_events(a: &[Event], b: &[Event]) -> Vec<DiffRow> {
    let mut pairs = BTreeMap::new();
    for (side, events) in [a, b].into_iter().enumerate() {
        for event in events {
            let key = (event.path.as_str(), event.attr, event.field);
            let selected: &mut Option<&Event> = &mut pairs.entry(key).or_insert([None; 2])[side];
            // Duplicates: prefer istat, then the earliest time; a full tie keeps the first in input order.
            let rank = |e: &Event| (e.source != "istat", timestamp_ns(e.ts));
            if selected.is_none_or(|old| rank(event) < rank(old)) {
                *selected = Some(event);
            }
        }
    }

    pairs
        .into_iter()
        .map(|((path, attr, field), [a, b])| {
            let resolution_ns = a
                .into_iter()
                .chain(b)
                .map(|event| event.resolution_ns)
                .max()
                .unwrap_or_default();
            let (class, delta_ns) = match (a, b) {
                (Some(a), Some(b)) => {
                    let a_ns = timestamp_ns(a.ts);
                    let b_ns = timestamp_ns(b.ts);
                    let bucket_ns = i128::from(resolution_ns.max(1));
                    if a_ns.div_euclid(bucket_ns) == b_ns.div_euclid(bucket_ns) {
                        (DiffClass::Same, None)
                    } else {
                        (DiffClass::Changed, Some(b_ns - a_ns))
                    }
                }
                (Some(_), None) => (DiffClass::OnlyA, None),
                (None, Some(_)) => (DiffClass::OnlyB, None),
                (None, None) => unreachable!("each key has at least one event"),
            };
            DiffRow {
                path: path.to_owned(),
                attr,
                field,
                class,
                a: a.map(|event| event.ts),
                b: b.map(|event| event.ts),
                delta_ns,
                resolution_ns,
            }
        })
        .collect()
}

pub(crate) fn csv_time(ts: Option<Ts>) -> io::Result<String> {
    let Some(ts) = ts else {
        return Ok(String::new());
    };
    let time = DateTime::from_timestamp(ts.secs, ts.nanos)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "timestamp out of range"))?;
    Ok(time.to_rfc3339_opts(SecondsFormat::Nanos, true))
}

pub fn write_diff_csv<W: Write>(rows: &[DiffRow], w: W) -> io::Result<()> {
    let mut w = csv::Writer::from_writer(w);
    w.write_record([
        "path", "attr", "field", "class", "time_a", "time_b", "delta_ms", "resolution_ns",
    ])?;
    for row in rows {
        let attr = match row.attr {
            Some(Attr::Si) => "SI",
            Some(Attr::Fn) => "FN",
            None => "",
        };
        let field = match row.field {
            Field::B => "B",
            Field::M => "M",
            Field::A => "A",
            Field::C => "C",
        };
        let delta_ms = row
            .delta_ns
            .map(|delta| (delta / 1_000_000).to_string())
            .unwrap_or_default();
        w.write_record([
            &row.path,
            attr,
            field,
            row.class.as_str(),
            &csv_time(row.a)?,
            &csv_time(row.b)?,
            &delta_ms,
            &row.resolution_ns.to_string(),
        ])?;
    }
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{body::parse_body, istat::parse_istat, timeline::build_events, tsk::FsType};

    const SEC: u64 = 1_000_000_000;

    fn event(path: &str, secs: i64, resolution_ns: u64) -> Event {
        Event {
            fs: "fat32".into(),
            inode: "6".into(),
            path: path.into(),
            deleted: false,
            attr: None,
            field: Field::M,
            ts: Ts { secs, nanos: 0 },
            resolution_ns,
            utc_offset_min: None,
            source: "body".into(),
            flag: None,
        }
    }

    #[test]
    fn compares_timestamp_buckets() {
        // 10 and 11 share a two-second bucket. 11 and 12 straddle its boundary.
        for (a, b, class, delta) in [
            (10, 10, DiffClass::Same, None),
            (10, 11, DiffClass::Same, None),
            (11, 12, DiffClass::Changed, Some(i128::from(SEC))),
            (-1, 0, DiffClass::Changed, Some(i128::from(SEC))),
        ] {
            let rows = diff_events(&[event("/file", a, 2 * SEC)], &[event("/file", b, SEC)]);
            assert_eq!((rows[0].class, rows[0].delta_ns), (class, delta));
            assert_eq!(rows[0].resolution_ns, 2 * SEC);
        }
    }

    #[test]
    fn orders_keys_and_keeps_attributes_and_fields_separate() {
        let file = event("/a", 10, SEC);
        let birth = Event { field: Field::B, ..file.clone() };
        let si = Event { attr: Some(Attr::Si), ..file.clone() };
        let fn_attr = Event { attr: Some(Attr::Fn), ..file.clone() };
        let b_only = event("/b", 20, 2 * SEC);
        let rows = diff_events(&[fn_attr, si, file.clone(), birth], &[b_only, file]);
        let keys: Vec<_> = rows
            .iter()
            .map(|row| (row.path.as_str(), row.attr, row.field, row.class))
            .collect();
        assert_eq!(
            keys,
            [
                ("/a", None, Field::B, DiffClass::OnlyA),
                ("/a", None, Field::M, DiffClass::Same),
                ("/a", Some(Attr::Si), Field::M, DiffClass::OnlyA),
                ("/a", Some(Attr::Fn), Field::M, DiffClass::OnlyA),
                ("/b", None, Field::M, DiffClass::OnlyB),
            ]
        );
        assert_eq!((rows[0].b, rows[0].delta_ns, rows[0].resolution_ns), (None, None, SEC));
        assert_eq!((rows[4].a, rows[4].delta_ns, rows[4].resolution_ns), (None, None, 2 * SEC));
    }

    #[test]
    fn prefers_istat_then_earliest_and_ignores_deleted_flag() {
        let body = event("/file", 10, SEC);
        let istat = Event { source: "istat".into(), ..event("/file", 20, SEC) };
        let a = [body.clone(), Event { source: "istat".into(), ..event("/file", 30, SEC) }, istat];
        let b = [event("/file", 25, SEC), Event { deleted: true, ..event("/file", 20, SEC) }];
        let rows = diff_events(&a, &b);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].class, DiffClass::Same);
        assert_eq!(rows[0].a.unwrap().secs, 20);
        assert_eq!(rows[0].b.unwrap().secs, 20);
    }

    #[test]
    fn csv_formats_raw_times_and_signed_delta() {
        let a = Event {
            attr: Some(Attr::Fn),
            ts: Ts { secs: 2, nanos: 1 },
            ..event("/a,b", 2, 1)
        };
        let b = Event { ts: Ts { secs: 0, nanos: 500_000_000 }, ..a.clone() };
        let rows = diff_events(&[a, event("/missing", 1, SEC)], &[b]);
        assert_eq!(rows[0].delta_ns, Some(-1_500_000_001));
        let mut csv = Vec::new();
        write_diff_csv(&rows, &mut csv).unwrap();
        assert_eq!(
            String::from_utf8(csv).unwrap(),
            concat!(
                "path,attr,field,class,time_a,time_b,delta_ms,resolution_ns\n",
                "\"/a,b\",FN,M,changed,1970-01-01T00:00:02.000000001Z,1970-01-01T00:00:00.500000000Z,-1500,1\n",
                "/missing,,M,only_a,1970-01-01T00:00:01.000000000Z,,,1000000000\n",
            )
        );
    }

    fn fixture_events(dir: &str, fs: FsType) -> Vec<Event> {
        let root = format!("{}/tests/fixtures/{dir}", env!("CARGO_MANIFEST_DIR"));
        let body = parse_body(&std::fs::read_to_string(format!("{root}/body.txt")).unwrap()).unwrap();
        let istats: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|file| file.unwrap().path())
            .filter(|path| path.file_name().unwrap().to_str().unwrap().starts_with("istat-"))
            .map(|path| parse_istat(&std::fs::read_to_string(path).unwrap(), fs).unwrap())
            .collect();
        build_events(fs, &body, &istats)
    }

    #[test]
    fn compares_fat32_and_exfat_fixtures() {
        let fat32 = fixture_events("fat32", FsType::Fat32);
        let exfat = fixture_events("exfat", FsType::Exfat);
        let rows = diff_events(&fat32, &exfat);
        let get = |path, field| rows.iter().find(|row| row.path == path && row.field == field).unwrap();
        let modified = get("/c.txt", Field::M);
        assert_eq!(modified.class, DiffClass::Changed);
        assert_eq!(modified.delta_ns, Some(11_002 * i128::from(SEC)));
        assert_eq!(modified.resolution_ns, 2 * SEC);
        let accessed = get("/c.txt", Field::A);
        assert_eq!(accessed.class, DiffClass::Changed);
        assert_eq!(accessed.resolution_ns, 86_400 * SEC);
        let created = get("/b_renamed.bin", Field::B);
        assert_eq!(created.delta_ns, Some(11_000 * i128::from(SEC)));
        assert_eq!(created.resolution_ns, SEC);
    }
}
