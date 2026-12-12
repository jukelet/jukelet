//! The contract suite of the storage port (ADR 0006).
//!
//! Every implementation runs it: the store in memory, the database of the hosts, later the flash store of the
//! firmware. The functions panic, as tests do, at the first rule a store breaks.

use super::{Entry, Purge, Record, Store, StoreError, Write};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

fn put(collection: &str, key: &str, value: &[u8]) -> Write {
    Write::Put {
        collection: collection.into(),
        key: key.into(),
        value: value.into(),
    }
}

fn delete(collection: &str, key: &str) -> Write {
    Write::Delete {
        collection: collection.into(),
        key: key.into(),
    }
}

fn append(journal: &str, entry: &[u8]) -> Write {
    Write::Append {
        journal: journal.into(),
        entry: entry.into(),
    }
}

fn truncate(journal: &str, before: u64) -> Write {
    Write::Truncate {
        journal: journal.into(),
        before,
    }
}

fn erase(journal: &str, from: u64, before: u64) -> Write {
    Write::Erase {
        journal: journal.into(),
        from,
        before,
    }
}

fn keys(records: &[Record]) -> Vec<&str> {
    records.iter().map(|record| record.key.as_str()).collect()
}

fn positions(entries: &[Entry]) -> Vec<u64> {
    entries.iter().map(|entry| entry.position).collect()
}

/// Takes a store through the contract. `new` returns a store with nothing in it, every time it is called, and that
/// nothing else uses, so that a purge is never held.
pub fn check(new: &mut dyn FnMut() -> Box<dyn Store>) {
    records(&mut *new());
    scans(&mut *new());
    journals(&mut *new());
    batches(&mut *new());
    names(&mut *new());
    erasures(&mut *new());
    last_positions(&mut *new());
    purges(&mut *new());
}

fn records(store: &mut dyn Store) {
    assert_eq!(
        store.get("progress", "mia/sam"),
        Ok(None),
        "a new store is empty"
    );
    assert_eq!(
        store.apply(vec![put("progress", "mia/sam", b"episode 3")]),
        Ok(vec![])
    );
    assert_eq!(
        store.get("progress", "mia/sam"),
        Ok(Some(b"episode 3".to_vec()))
    );

    assert_eq!(
        store.get("counters", "mia/sam"),
        Ok(None),
        "collections do not share keys"
    );
    assert_eq!(
        store.get("progress", "mia/sa"),
        Ok(None),
        "a key is not a prefix"
    );

    store
        .apply(vec![put("progress", "mia/sam", b"episode 4")])
        .unwrap();
    assert_eq!(
        store.get("progress", "mia/sam"),
        Ok(Some(b"episode 4".to_vec())),
        "a put replaces"
    );

    // Values are bytes: empty, zero and every byte value come back as they went in.
    let every_byte: Vec<u8> = (0..=255).collect();
    store
        .apply(vec![
            put("blobs", "empty", b""),
            put("blobs", "bytes", &every_byte),
        ])
        .unwrap();
    assert_eq!(
        store.get("blobs", "empty"),
        Ok(Some(vec![])),
        "an empty value is a value"
    );
    assert_eq!(store.get("blobs", "bytes"), Ok(Some(every_byte)));

    // Keys are text of any kind, also empty.
    for key in [
        "",
        " ",
        "Zażółć gęślą jaźń",
        "a/b%c_d",
        "it's \"quoted\"",
        "📖",
    ] {
        store.apply(vec![put("odd", key, key.as_bytes())]).unwrap();
        assert_eq!(
            store.get("odd", key),
            Ok(Some(key.as_bytes().to_vec())),
            "the key {key:?}"
        );
    }

    store.apply(vec![delete("progress", "mia/sam")]).unwrap();
    assert_eq!(
        store.get("progress", "mia/sam"),
        Ok(None),
        "a deleted record is gone"
    );
    assert_eq!(
        store.apply(vec![delete("progress", "mia/sam")]),
        Ok(vec![]),
        "deleting nothing succeeds"
    );
    assert_eq!(store.apply(vec![delete("never", "seen")]), Ok(vec![]));
}

fn scans(store: &mut dyn Store) {
    assert_eq!(
        store.scan("progress", "", 10),
        Ok(vec![]),
        "an unknown collection is empty"
    );

    // Written out of order, with a neighbouring collection on each side.
    let writes = ["b", "a/2", "a/10", "a", "ż", "B", "a/1"]
        .map(|key| put("progress", key, key.as_bytes()))
        .into_iter()
        .chain([
            put("progres", "x", b"before"),
            put("progress2", "a", b"after"),
        ]);
    store.apply(writes.collect()).unwrap();

    let all = store.scan("progress", "", 100).unwrap();
    assert_eq!(
        keys(&all),
        ["B", "a", "a/1", "a/10", "a/2", "b", "ż"],
        "keys order by their bytes"
    );
    assert_eq!(all[2].value, b"a/1");

    assert_eq!(
        keys(&store.scan("progress", "a/", 100).unwrap()),
        ["a/1", "a/10", "a/2", "b", "ż"]
    );
    assert_eq!(
        keys(&store.scan("progress", "a/10", 2).unwrap()),
        ["a/10", "a/2"],
        "from is inclusive"
    );
    assert_eq!(keys(&store.scan("progress", "c", 100).unwrap()), ["ż"]);
    assert_eq!(store.scan("progress", "żż", 100), Ok(vec![]));
    assert_eq!(
        store.scan("progress", "", 0),
        Ok(vec![]),
        "a limit of nothing"
    );

    // Paging: continue from just after the last key.
    let mut seen: Vec<String> = Vec::new();
    let mut from = String::new();
    loop {
        let page = store.scan("progress", &from, 3).unwrap();
        let Some(last) = page.last() else { break };
        from = alloc::format!("{}\0", last.key);
        seen.extend(page.into_iter().map(|record| record.key));
    }
    assert_eq!(
        seen,
        ["B", "a", "a/1", "a/10", "a/2", "b", "ż"],
        "pages of three reach every record once"
    );
}

fn journals(store: &mut dyn Store) {
    assert_eq!(
        store.read("history", 1, 10),
        Ok(vec![]),
        "an unknown journal is empty"
    );

    assert_eq!(
        store.apply(vec![append("history", b"one")]),
        Ok(vec![1]),
        "positions start at 1"
    );
    assert_eq!(
        store.apply(vec![append("history", b"two"), append("history", b"three")]),
        Ok(vec![2, 3])
    );
    assert_eq!(
        store.apply(vec![append("audit", b"other")]),
        Ok(vec![1]),
        "each journal counts for itself"
    );

    let all = store.read("history", 0, 10).unwrap();
    assert_eq!(positions(&all), [1, 2, 3]);
    assert_eq!(all[1].entry, b"two");
    assert_eq!(
        positions(&store.read("history", 2, 10).unwrap()),
        [2, 3],
        "from is inclusive"
    );
    assert_eq!(positions(&store.read("history", 1, 2).unwrap()), [1, 2]);
    assert_eq!(
        store.read("history", 4, 10),
        Ok(vec![]),
        "nothing after the end"
    );
    assert_eq!(store.read("history", u64::MAX, 10), Ok(vec![]));

    // Truncation drops the beginning and never gives a position a second entry.
    store.apply(vec![truncate("history", 3)]).unwrap();
    assert_eq!(positions(&store.read("history", 0, 10).unwrap()), [3]);
    assert_eq!(store.apply(vec![append("history", b"four")]), Ok(vec![4]));
    store.apply(vec![truncate("history", 100)]).unwrap();
    assert_eq!(
        store.read("history", 0, 10),
        Ok(vec![]),
        "truncating past the end empties the journal"
    );
    assert_eq!(
        store.apply(vec![append("history", b"five")]),
        Ok(vec![5]),
        "positions are not reused"
    );
    assert_eq!(
        store.apply(vec![truncate("history", 2), truncate("unknown", 7)]),
        Ok(vec![])
    );
    assert_eq!(
        positions(&store.read("history", 0, 10).unwrap()),
        [5],
        "truncating before the start changes nothing"
    );
    assert_eq!(
        positions(&store.read("audit", 0, 10).unwrap()),
        [1],
        "other journals are untouched"
    );
}

fn erasures(store: &mut dyn Store) {
    let writes = (1..=6)
        .map(|number| append("history", &[number]))
        .chain([append("audit", b"other")]);
    assert_eq!(store.apply(writes.collect()), Ok(vec![1, 2, 3, 4, 5, 6, 1]));
    let history = |store: &dyn Store| positions(&store.read("history", 0, 10).unwrap());

    // A period from the middle.
    store.apply(vec![erase("history", 2, 4)]).unwrap();
    assert_eq!(
        history(store),
        [1, 4, 5, 6],
        "from is inclusive and before is not"
    );
    assert_eq!(
        store.read("history", 4, 1).unwrap()[0].entry,
        [4],
        "the entries after the gap keep their positions"
    );
    assert_eq!(
        positions(&store.read("history", 2, 10).unwrap()),
        [4, 5, 6],
        "a read from inside the gap starts after it"
    );
    assert_eq!(
        positions(&store.read("history", 1, 2).unwrap()),
        [1, 4],
        "a limit counts entries, not positions"
    );

    // Ranges that hold nothing.
    let nothing = vec![
        erase("history", 2, 4),
        erase("history", 5, 5),
        erase("history", 6, 5),
        erase("history", u64::MAX - 1, u64::MAX),
        erase("unknown", 1, 10),
    ];
    assert_eq!(store.apply(nothing), Ok(vec![]));
    assert_eq!(
        history(store),
        [1, 4, 5, 6],
        "an empty range, an erased one or one beyond the end changes nothing"
    );
    assert_eq!(
        store.last("unknown"),
        Ok(0),
        "erasing does not make a journal"
    );

    // To the end, and from the start.
    store.apply(vec![erase("history", 5, u64::MAX)]).unwrap();
    assert_eq!(
        history(store),
        [1, 4],
        "erasing before the largest position reaches the end"
    );
    assert_eq!(
        store.apply(vec![append("history", b"seven")]),
        Ok(vec![7]),
        "positions are not reused"
    );
    store.apply(vec![erase("history", 0, 2)]).unwrap();
    assert_eq!(history(store), [4, 7]);

    // In a batch, an erasure applies where it stands among the other writes.
    let batch = vec![
        append("history", b"eight"),
        erase("history", 7, 9),
        append("history", b"nine"),
        truncate("history", 5),
    ];
    assert_eq!(store.apply(batch), Ok(vec![8, 9]));
    assert_eq!(history(store), [9]);

    store.apply(vec![erase("history", 0, u64::MAX)]).unwrap();
    assert_eq!(
        store.read("history", 0, 10),
        Ok(vec![]),
        "erasing every position empties the journal"
    );
    assert_eq!(store.apply(vec![append("history", b"ten")]), Ok(vec![10]));
    assert_eq!(
        positions(&store.read("audit", 0, 10).unwrap()),
        [1],
        "other journals are untouched"
    );
}

fn last_positions(store: &mut dyn Store) {
    assert_eq!(
        store.last("history"),
        Ok(0),
        "an unknown journal has no last position"
    );
    store
        .apply(vec![
            append("history", b"one"),
            append("history", b"two"),
            append("audit", b"other"),
        ])
        .unwrap();
    assert_eq!(store.last("history"), Ok(2));
    assert_eq!(
        store.last("audit"),
        Ok(1),
        "each journal has its own last position"
    );

    store.apply(vec![erase("history", 2, 3)]).unwrap();
    assert_eq!(
        store.last("history"),
        Ok(2),
        "erasing the last entry keeps its position"
    );
    store.apply(vec![truncate("history", 100)]).unwrap();
    assert_eq!(
        store.last("history"),
        Ok(2),
        "an emptied journal keeps its last position"
    );
    assert_eq!(
        store.apply(vec![append("history", b"three")]),
        Ok(vec![3]),
        "the next append follows the last position"
    );
    assert_eq!(store.last("history"), Ok(3));

    let refused = vec![append("history", b"never"), put("", "nowhere", b"x")];
    assert_eq!(store.apply(refused), Err(StoreError::InvalidName));
    assert_eq!(
        store.last("history"),
        Ok(3),
        "a refused append moves nothing"
    );
    store.apply(vec![put("history", "key", b"record")]).unwrap();
    assert_eq!(
        store.last("history"),
        Ok(3),
        "a collection of the same name is not the journal"
    );
}

fn purges(store: &mut dyn Store) {
    assert!(
        store.size().is_ok(),
        "a store says its size, or that it cannot"
    );
    assert_eq!(store.purge(), Ok(Purge::Done), "an empty store purges");
    let writes = (1..=6).map(|number| append("history", &[number])).chain([
        put("progress", "mia/sam", b"episode 3"),
        put("progress", "mia/gone", b"x"),
        append("audit", b"other"),
    ]);
    store.apply(writes.collect()).unwrap();
    let deletions = vec![
        erase("history", 3, 5),
        truncate("history", 2),
        delete("progress", "mia/gone"),
    ];
    store.apply(deletions).unwrap();
    let held = |store: &dyn Store| {
        (
            store.read("history", 0, 10),
            store.read("audit", 0, 10),
            store.scan("progress", "", 10),
            store.last("history"),
        )
    };
    let before = held(store);

    assert_eq!(store.purge(), Ok(Purge::Done));
    assert_eq!(
        held(store),
        before,
        "a purge changes nothing that the store holds"
    );
    assert_eq!(
        store.apply(vec![append("history", b"seven")]),
        Ok(vec![7]),
        "positions go on after a purge"
    );
    assert_eq!(store.purge(), Ok(Purge::Done), "a purge may come again");
}

fn batches(store: &mut dyn Store) {
    // The writes of a batch apply in order.
    let batch = vec![
        put("progress", "a", b"first"),
        put("progress", "a", b"second"),
        put("progress", "b", b"gone"),
        delete("progress", "b"),
        append("history", b"played a"),
        put("counters", "a", b"1"),
        append("history", b"played a again"),
        append("audit", b"limit raised"),
    ];
    assert_eq!(
        store.apply(batch),
        Ok(vec![1, 2, 1]),
        "positions come in the order of the appends"
    );
    assert_eq!(store.get("progress", "a"), Ok(Some(b"second".to_vec())));
    assert_eq!(store.get("progress", "b"), Ok(None));
    assert_eq!(store.apply(vec![]), Ok(vec![]), "an empty batch is nothing");

    // A batch with one write that cannot be made changes nothing at all.
    let broken = vec![
        put("progress", "a", b"third"),
        delete("counters", "a"),
        append("history", b"never happened"),
        truncate("history", 2),
        erase("history", 1, 3),
        put("", "nowhere", b"x"),
    ];
    assert_eq!(store.apply(broken), Err(StoreError::InvalidName));
    assert_eq!(
        store.get("progress", "a"),
        Ok(Some(b"second".to_vec())),
        "the put was not made"
    );
    assert_eq!(
        store.get("counters", "a"),
        Ok(Some(b"1".to_vec())),
        "the delete was not made"
    );
    assert_eq!(
        positions(&store.read("history", 0, 10).unwrap()),
        [1, 2],
        "nothing appended, truncated or erased"
    );
    assert_eq!(
        store.apply(vec![append("history", b"next")]),
        Ok(vec![3]),
        "the refused append took no position"
    );
}

fn names(store: &mut dyn Store) {
    let invalid = Err(StoreError::InvalidName);
    assert_eq!(store.get("", "key"), invalid);
    assert_eq!(store.scan("", "", 10), Err(StoreError::InvalidName));
    assert_eq!(store.read("", 0, 10), Err(StoreError::InvalidName));
    assert_eq!(store.last(""), Err(StoreError::InvalidName));
    for write in [
        put("", "k", b"v"),
        delete("", "k"),
        append("", b"e"),
        truncate("", 1),
        erase("", 1, 2),
    ] {
        assert_eq!(store.apply(vec![write]), Err(StoreError::InvalidName));
    }
    // A record collection and a journal may have the same name; they are different things.
    store
        .apply(vec![
            put("history", "key", b"record"),
            append("history", b"entry"),
        ])
        .unwrap();
    assert_eq!(store.get("history", "key"), Ok(Some(b"record".to_vec())));
    assert_eq!(store.read("history", 0, 10).unwrap().len(), 1);
    assert_eq!(keys(&store.scan("history", "", 10).unwrap()), ["key"]);
}

/// Checks that what a store took is still there when the same storage is opened again. `open` opens the same
/// storage every time; the suite drops one store before it opens the next. A store in memory has no storage to
/// open again and does not run this.
pub fn check_durable(open: &mut dyn FnMut() -> Box<dyn Store>) {
    {
        let mut store = open();
        let batch = vec![
            put("progress", "mia/sam", b"episode 3"),
            put("progress", "mia/gone", b"x"),
            append("history", b"one"),
            append("history", b"two"),
            append("history", b"three"),
            append("audit", b"a"),
            append("audit", b"b"),
            append("audit", b"c"),
            append("audit", b"d"),
        ];
        assert_eq!(store.apply(batch), Ok(vec![1, 2, 3, 1, 2, 3, 4]));
        let deletions = vec![
            delete("progress", "mia/gone"),
            truncate("history", 3),
            erase("audit", 2, 4),
        ];
        store.apply(deletions).unwrap();
        assert_eq!(store.purge(), Ok(Purge::Done));
    }
    {
        let mut store = open();
        assert_eq!(
            store.get("progress", "mia/sam"),
            Ok(Some(b"episode 3".to_vec())),
            "a record survives"
        );
        assert_eq!(
            store.get("progress", "mia/gone"),
            Ok(None),
            "a delete survives"
        );
        assert_eq!(
            positions(&store.read("history", 0, 10).unwrap()),
            [3],
            "a journal survives, truncated"
        );
        assert_eq!(
            positions(&store.read("audit", 0, 10).unwrap()),
            [1, 4],
            "an erasure survives"
        );
        assert_eq!(store.last("audit"), Ok(4), "the last position survives");
        assert_eq!(
            store.apply(vec![append("history", b"four")]),
            Ok(vec![4]),
            "positions continue"
        );
        store.apply(vec![truncate("history", 100)]).unwrap();
    }
    let mut store = open();
    assert_eq!(store.read("history", 0, 10), Ok(vec![]));
    assert_eq!(
        store.apply(vec![append("history", b"five")]),
        Ok(vec![5]),
        "an emptied journal keeps its count"
    );
}
