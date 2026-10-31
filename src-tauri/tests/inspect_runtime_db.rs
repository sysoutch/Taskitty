//! Manual, read-only diagnostic for the real per-user runtime database.
use rusqlite::Connection;

#[test]
#[ignore = "reads the real per-user Taskitty database; run explicitly"]
fn dump() {
    let dir = dirs::data_dir().unwrap().join("taskitty");
    let path = dir.join("taskitty.sqlite");
    println!("DB path: {}", path.display());
    let conn = Connection::open(&path).expect("open runtime db");

    let cards: Vec<(i64, i64, String, i64, i64, String)> = {
        let mut st =
            conn.prepare("SELECT id, list_id, name, position, deleted, added_datetime FROM card ORDER BY id")
                .unwrap();
        st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };
    println!("ALL CARDS (id, list_id, name, position, deleted, added):");
    for c in &cards {
        println!("  card {:?} list={:?} pos={} '{}' deleted={} @ {}", c.0, c.1, c.3, c.2, c.4, c.5);
    }

    let lists: Vec<(i64, i64, String, i64)> = {
        let mut st = conn.prepare("SELECT id, board_id, name, deleted FROM list ORDER BY id").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    println!("ALL LISTS (id, board_id, name, deleted):");
    for l in &lists {
        println!("  list {:?} board={:?} '{}' deleted={}", l.0, l.1, l.2, l.3);
    }

    let boards: Vec<(i64, String, i64)> = {
        let mut st = conn.prepare("SELECT id, name, deleted FROM board ORDER BY id").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().collect::<Result<_, _>>().unwrap()
    };
    println!("BOARDS: {boards:?}");

    let active_e2e_boards: i64 = conn
        .query_row("SELECT COUNT(*) FROM board WHERE name LIKE 'E2E pass%' AND deleted = 0", [], |r| r.get(0))
        .unwrap();
    let active_e2e_lists: i64 = conn
        .query_row("SELECT COUNT(*) FROM list WHERE name LIKE 'E2E pass%' AND deleted = 0", [], |r| r.get(0))
        .unwrap();
    let active_e2e_cards: i64 = conn
        .query_row("SELECT COUNT(*) FROM card WHERE name LIKE 'E2E pass%' AND deleted = 0", [], |r| r.get(0))
        .unwrap();
    println!("ACTIVE E2E rows: boards={active_e2e_boards}, lists={active_e2e_lists}, cards={active_e2e_cards}");
    assert_eq!((active_e2e_boards, active_e2e_lists, active_e2e_cards), (0, 0, 0));

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    println!("NOW (UTC): {now}");

    // Now run the EXACT backend read path against this live db.
    use taskitty_lib::query;
    let conn = taskitty_lib::sql::Connection::from(conn);
    for (bid, bname, deleted) in &boards {
        if *deleted != 0 {
            continue;
        }
        match query::load_board(&conn, *bid) {
            Ok(b) => {
                eprintln!("LOAD_BOARD {bid} ({bname}):");
                for l in &b.lists {
                    eprintln!(
                        "  list {} '{}' -> {} tasks: {:?}",
                        l.id,
                        l.name,
                        l.tasks.len(),
                        l.tasks.iter().map(|t| (t.id, t.name.clone())).collect::<Vec<_>>()
                    );
                }
            }
            Err(e) => eprintln!("LOAD_BOARD {bid} ERR: {e}"),
        }
    }
}

