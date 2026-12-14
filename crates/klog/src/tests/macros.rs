use std::{string::String, vec::Vec};

use crate::{LOG, Level, MAX_LEN, Read};

/// Reads all records from [`LOG`] after `cursor` as levels and messages.
fn drain(cursor: &mut crate::Cursor) -> Vec<(Level, String)> {
    let mut buf = [0; MAX_LEN];
    let mut records = Vec::new();
    loop {
        match LOG.read(cursor, &mut buf) {
            Read::Record(record) => {
                let message = core::str::from_utf8(&buf[..record.len]).unwrap();
                records.push((record.level, message.into()));
            }
            Read::Empty => return records,
            other => panic!("unexpected {other:?}"),
        }
    }
}

// This is the only test that writes to the global ring, so that tests
// running in parallel do not see each other's records.
#[test]
fn macros_write_to_the_global_ring() {
    let mut cursor = LOG.cursor();
    let pages = 3;

    crate::error!("error {}", 1);
    crate::warn!("warn");
    crate::info!("mapped {pages} pages");
    crate::debug!("debug {:?}", Some(2),);
    crate::trace!("trace");
    crate::log!(Level::Info, "explicit {}", "level");

    let expected = [
        (Level::Error, "error 1"),
        (Level::Warn, "warn"),
        (Level::Info, "mapped 3 pages"),
        (Level::Debug, "debug Some(2)"),
        (Level::Trace, "trace"),
        (Level::Info, "explicit level"),
    ];
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(level, message)| (level, message.into()))
        .collect();
    assert_eq!(drain(&mut cursor), expected);
}
