//! Anyone in a room can write a message with any HTML in it. Reading it must not crash, and
//! whatever comes out must keep what the apps rely on when they draw it.
#![no_main]

use std::collections::HashSet;

use libfuzzer_sys::fuzz_target;
use photon_api::formatted::{Block, FormattedBody, RunLink, Table};
use photon_fuzz::emoticon::{LONGEST_NAME, MOST, MOST_DIFFERENT};
use photon_fuzz::formatted::parse;

/// The addresses a press may open.
const SCHEMES: [&str; 5] = ["https:", "http:", "mailto:", "matrix:", "steam:"];

fn depth(blocks: &[Block]) -> usize {
    let inner = |block: &Block| match block {
        Block::Quote(blocks) => depth(blocks),
        Block::List { items, .. } => items.iter().map(|item| depth(item)).max().unwrap_or(0),
        Block::Table(table) => {
            assert_table(table);
            0
        }
        Block::Heading { level, .. } => {
            assert!((1..=6).contains(level));
            0
        }
        _ => 0,
    };
    blocks.iter().map(|block| 1 + inner(block)).max().unwrap_or(0)
}

fn assert_table(table: &Table) {
    let columns = table.rows.first().expect("a table has rows").len();
    assert!((1..=Table::MAX_COLUMNS).contains(&columns));
    assert!(columns * table.rows.len() <= Table::MAX_CELLS);
    assert!(table.rows.iter().all(|row| row.len() == columns));
}

fuzz_target!(|html: &str| {
    for (notifies_room, prefix) in [(false, ""), (true, "Ada ")] {
        let Some(body) = parse(html, notifies_room, prefix) else {
            continue;
        };
        assert!(!body.blocks.is_empty());
        assert!(depth(&body.blocks) <= FormattedBody::MAX_DEPTH + 1);

        let mut emoji = 0;
        let mut different = HashSet::new();
        body.for_each_run(&mut |run| {
            assert!(!run.text.is_empty());
            assert!(!run.text.contains('\0'));
            if let Some(RunLink::Address(href) | RunLink::Disguised { href, .. }) = &run.link {
                let href = href.to_ascii_lowercase();
                assert!(SCHEMES.iter().any(|scheme| href.starts_with(scheme)));
            }
            if let Some(emoticon) = &run.emoticon {
                assert!(emoticon.picture.as_str().starts_with("mxc://"));
                assert!(emoticon.name.chars().count() <= LONGEST_NAME);
                emoji += 1;
                different.insert(emoticon.picture.as_str().to_owned());
            }
        });
        assert!(emoji <= MOST);
        assert!(different.len() <= MOST_DIFFERENT);
    }
});
