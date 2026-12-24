//! The real files: the free samples, checked against the numbers the Python
//! package and AlphaQuick's replay tools produce for them.
//!
//! These tests run when `ALPHAQUICK_SAMPLES_DIR` names a directory holding
//! the sample files under their folders on alphaquick.io
//! (`hyperliquid-orderlog/SPOT/PURR_USDC_HLC_20261124.bin.lz4`, ...):
//! `tests/samples.txt` lists the small ones CI downloads, with their URLs and
//! SHA-256, and `tests/samples-large.txt` the xyz:CL order log (470 MB), which
//! CI reads only when asked. Each test is skipped when its file is missing,
//! unless `ALPHAQUICK_REQUIRE_SAMPLES` says it must run: `1` for the small
//! samples (CI sets it), `all` for the large one too. A required sample that is
//! missing then fails its test instead of letting it pass unrun.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use alphaquick::continuity;
use alphaquick::l2::{self, Event};
use alphaquick::orderlog::{Reader, Record, Replay, Status, DEX_SPOT, ORDER_SECOND_SIDE};
use alphaquick::outcome::TradeKind;
use alphaquick::time::UtcDateTime;
use alphaquick::{names, L2Book, OrderBook, Side};

/// A small sample (`tests/samples.txt`).
fn sample(name: &str) -> Option<PathBuf> {
    find_sample(name, false)
}

/// The large sample (`tests/samples-large.txt`).
fn large_sample(name: &str) -> Option<PathBuf> {
    find_sample(name, true)
}

fn find_sample(name: &str, large: bool) -> Option<PathBuf> {
    let required = match std::env::var("ALPHAQUICK_REQUIRE_SAMPLES").as_deref() {
        Ok("all") => true,
        Ok("1") => !large,
        _ => false,
    };
    let Some(dir) = std::env::var_os("ALPHAQUICK_SAMPLES_DIR") else {
        assert!(
            !required,
            "{name} is required (ALPHAQUICK_REQUIRE_SAMPLES) but ALPHAQUICK_SAMPLES_DIR is not set"
        );
        eprintln!("skipped: ALPHAQUICK_SAMPLES_DIR is not set");
        return None;
    };
    let path = PathBuf::from(dir).join(name);
    if !path.is_file() {
        assert!(
            !required,
            "{} is required (ALPHAQUICK_REQUIRE_SAMPLES) but missing",
            path.display()
        );
        eprintln!("skipped: {} is missing", path.display());
        return None;
    }
    Some(path)
}

#[derive(Debug, Default, PartialEq)]
struct Counts {
    snap_orders: usize,
    blocks: usize,
    orders: usize,
    trades: usize,
    positions: usize,
    kinds: BTreeMap<TradeKind, usize>,
}

fn count<R: std::io::Read>(replay: &mut Replay<R>) -> Counts {
    let mut counts = Counts::default();
    while let Some(record) = replay.next_record().unwrap() {
        match record {
            Record::SnapOrder(_) => counts.snap_orders += 1,
            Record::Block(_) => counts.blocks += 1,
            Record::Order(_) => counts.orders += 1,
            Record::Position(_) => counts.positions += 1,
            Record::Trade(_) => {
                counts.trades += 1;
                if let Some(kind) = replay.last_trade_kind() {
                    *counts.kinds.entry(kind).or_default() += 1;
                }
            }
            _ => {}
        }
    }
    counts
}

fn sides(book: &OrderBook) -> (usize, usize) {
    (book.order_count(Side::Bid), book.order_count(Side::Ask))
}

const PURR: &str = "hyperliquid-orderlog/SPOT/PURR_USDC_HLC_20261124.bin.lz4";
const ARSENAL: &str = "hyperliquid-orderlog/HIP4/2026-2027-UEFA-Champions-League-winner-Arsenal_id1481_HLC_20261124.bin.lz4";
const XYZ_CL: &str = "hyperliquid-orderlog/HIP3/xyz_CL_HLC_20261124.bin.lz4";
const L2_BTC: &str = "l2-depth-trades/BTC_HYPERLIQUID_20261127.bin.lz4";

#[test]
fn spot_order_log_purr_usdc() {
    let Some(path) = sample(PURR) else {
        return;
    };
    let name = names::parse_orderlog_name(&path).unwrap();
    assert_eq!(
        (name.coin.as_str(), name.market.as_str(), name.day),
        ("PURR/USDC", "spot", 20261124)
    );
    let mut replay = Replay::open(&path).unwrap();
    let counts = count(&mut replay);
    assert_eq!(
        (
            counts.snap_orders,
            counts.blocks,
            counts.orders,
            counts.trades,
            counts.positions
        ),
        (4_280, 155_638, 413_955, 3_599, 0)
    );
    assert!(counts.kinds.is_empty());
    assert_eq!(replay.accounts().len(), 1_147);
    let meta = replay.meta().unwrap();
    assert_eq!(
        (meta.coin.as_str(), meta.dex, meta.is_outcome()),
        ("PURR/USDC", DEX_SPOT, false)
    );
    // spot: a trade's start position is a balance, not a position
    assert!(!replay.tracks_positions() && replay.positions().is_empty());
    let book = replay.book();
    assert_eq!(sides(book), (540, 3_762));
    assert_eq!(
        (book.best_bid(), book.best_ask()),
        (Some(6_785_200), Some(6_799_700))
    );
    let front = book
        .queue(Side::Bid, book.best_bid().unwrap())
        .next()
        .unwrap();
    assert_eq!(front.size, 110_100_000_000);
    assert_eq!(
        replay.address(front.user_id).unwrap().to_string(),
        "0x399965e15d4e61ec3529cc98b7f7ebb93b733336"
    );
    let (blocks, crossings, _, _) = crossed_blocks(&path);
    assert_eq!((blocks, crossings), (155_638, 0));
}

#[test]
fn run_until_applies_blocks_and_runs_on_in_steps() {
    let Some(path) = sample(PURR) else {
        return;
    };
    let moment = UtcDateTime::new(2026, 11, 24, 12, 0, 0, 0)
        .unwrap()
        .to_ticks();
    let mut stepped = Replay::open(&path).unwrap();
    stepped.run_until(moment).unwrap();
    // USER records carry the time of later blocks: they must not stop the replay.
    let block = *stepped.block().expect("blocks before 12:00 were applied");
    assert!(block.time <= moment);
    assert!(!stepped.at_end(), "the file goes on after 12:00");
    assert!(
        block.time > moment - 10 * 10_000_000,
        "the last block is within ten seconds of 12:00"
    );
    let at_moment = (
        stepped.book().len(),
        stepped.book().best_bid(),
        stepped.book().best_ask(),
    );

    // The same moment again changes nothing; the next record is the block after it.
    stepped.run_until(moment).unwrap();
    assert_eq!(stepped.block().unwrap().number, block.number);
    match stepped.next_record().unwrap() {
        Some(Record::Block(next)) => assert!(next.time > moment && next.number > block.number),
        other => panic!("expected the next block, got {other:?}"),
    }
    stepped.run().unwrap();

    let mut whole = Replay::open(&path).unwrap();
    whole.run().unwrap();
    assert_eq!(stepped.block(), whole.block());
    assert!(stepped.at_end() && whole.at_end());
    // A moment after the file's last block: the replay says the file ended first.
    let mut past = Replay::open(&path).unwrap();
    past.run_until(moment + 24 * 3600 * 10_000_000).unwrap();
    assert!(past.at_end());
    assert_eq!(past.block(), whole.block());
    assert_eq!(stepped.accounts(), whole.accounts());
    let (a, b) = (stepped.book(), whole.book());
    assert_eq!(
        a.depth(Side::Bid, usize::MAX),
        b.depth(Side::Bid, usize::MAX)
    );
    assert_eq!(
        a.depth(Side::Ask, usize::MAX),
        b.depth(Side::Ask, usize::MAX)
    );
    for order in b.orders() {
        assert_eq!(a.get(order.oid).map(|o| o.size), Some(order.size));
        assert_eq!(a.queue_position(order.oid), b.queue_position(order.oid));
    }

    // A second run to the moment, from a fresh replay, gives the same book.
    let mut again = Replay::open(&path).unwrap();
    again.run_until(moment).unwrap();
    let book = again.book();
    assert_eq!((book.len(), book.best_bid(), book.best_ask()), at_moment);
}

#[test]
fn hip4_outcome_market_with_both_books() {
    let Some(path) = sample(ARSENAL) else {
        return;
    };
    let name = names::parse_orderlog_name(&path).unwrap();
    assert_eq!(
        (name.coin.as_str(), name.market.as_str(), name.day),
        ("HIP4:1481", "outcome", 20261124)
    );
    let mut replay = Replay::open(&path).unwrap();
    replay.run_until(0).unwrap();
    assert_eq!(
        replay.book().len(),
        102,
        "before the day: the day-start book"
    );
    let mut replay = Replay::open(&path).unwrap();
    let counts = count(&mut replay);
    assert_eq!(
        (
            counts.snap_orders,
            counts.blocks,
            counts.orders,
            counts.trades
        ),
        (102, 15_106, 22_462, 1_748)
    );
    let kinds: Vec<(TradeKind, usize)> = counts.kinds.into_iter().collect();
    assert_eq!(
        kinds,
        vec![
            (TradeKind::FirstBook, 127),
            (TradeKind::SecondBook, 209),
            (TradeKind::Mint, 669),
            (TradeKind::Merge, 733),
            (TradeKind::System, 10),
        ]
    );
    assert_eq!(replay.accounts().len(), 84);
    let meta = replay.meta().unwrap();
    assert_eq!(
        (meta.coin.as_str(), meta.dex, meta.asset, meta.size_decimals),
        ("HIP4:1481", DEX_SPOT, 65_535, 0)
    );
    assert!(meta.is_outcome() && meta.flags == 1);
    let info = replay.outcome().unwrap();
    assert_eq!((info.outcome, info.question_id), (Some(1481), Some(199)));
    assert_eq!(
        info.title,
        "2026/2027 UEFA Champions League winner \u{2014} Arsenal"
    );
    assert_eq!(info.sides, ["Yes".to_string(), "No".to_string()]);
    assert!(!replay.tracks_positions());
    let book = replay.book();
    assert_eq!(sides(book), (42, 34));
    assert_eq!(
        (book.best_bid(), book.best_ask()),
        (Some(14_827_000), Some(14_842_000))
    );
    let second = book
        .orders()
        .filter(|o| o.flags & ORDER_SECOND_SIDE != 0)
        .count();
    assert!(second > 0 && second < book.len());

    // HIP-4 markets allow no priority fees, and each taker order's fills take
    // the front of the exchange's queue at their price: the orders placed as
    // sells first, then the orders placed as buys, each by arrival.
    assert_eq!(sweeps_at_the_front(&path), EXPECTED_SWEEPS);
    let (blocks, crossings, _, _) = crossed_blocks(&path);
    assert_eq!((blocks, crossings), (15_106, 0));
}

const EXPECTED_SWEEPS: (usize, usize) = (1_358, 1_358);

/// `(sweeps, sweeps that took the front of the queue)`. A sweep is one taker
/// order's fills of resting orders in one block (system prints left out); it
/// took the front when it passed no order ahead of a maker it filled, leaving
/// out orders removed in that block without a fill (self-trade prevention,
/// cancels) and orders placed after the taker (a higher order id: the file
/// can list them before the trades of their block). The day's first sweep is
/// also checked: buys of No at 0.86824 filled the sells of No resting at the
/// 0.13176 bid before the buys of Yes placed earlier.
fn sweeps_at_the_front(path: &std::path::Path) -> (usize, usize) {
    let records: Vec<Record> = Reader::open(path).unwrap().map(|r| r.unwrap()).collect();
    let mut removed: HashMap<i64, Vec<u64>> = HashMap::new();
    for record in &records {
        if let Record::Order(order) = record {
            if order.status.removes_order() && order.status != Status::FILLED {
                removed.entry(order.time).or_default().push(order.oid);
            }
        }
    }
    let mut book = OrderBook::new();
    let (mut sweeps, mut front) = (0, 0);
    let mut i = 0;
    while i < records.len() {
        let mut group = 1;
        if let Record::Trade(trade) = &records[i] {
            if trade.has_maker_oid()
                && !trade.is_system_print()
                && book.get(trade.maker_oid).is_some()
            {
                while let Some(Record::Trade(next)) = records.get(i + group) {
                    if next.taker_oid != trade.taker_oid || next.time != trade.time {
                        break;
                    }
                    group += 1;
                }
                let fills: Vec<u64> = records[i..i + group]
                    .iter()
                    .filter_map(|r| match r {
                        Record::Trade(t) => Some(t.maker_oid),
                        _ => None,
                    })
                    .collect();
                let gone = removed.get(&trade.time);
                let mut passed = 0;
                for maker in fills.iter().filter_map(|oid| book.get(*oid)) {
                    for other in book.queue(maker.side, maker.price) {
                        if other.oid == maker.oid {
                            break;
                        }
                        passed += usize::from(
                            other.size > 0
                                && !fills.contains(&other.oid)
                                && !gone.is_some_and(|g| g.contains(&other.oid))
                                && other.oid < trade.taker_oid,
                        );
                    }
                }
                if sweeps == 0 {
                    let place = |oid| book.queue_position(oid).unwrap();
                    assert_eq!(place(614_494_184_900), (0, 0));
                    assert_eq!(place(614_491_683_517), (3, 637 * 100_000_000));
                }
                sweeps += 1;
                front += usize::from(passed == 0);
            }
        }
        for record in &records[i..i + group] {
            book.apply(record);
        }
        i += group;
    }
    (sweeps, front)
}

/// `(blocks, blocks whose book is crossed at their end)`, the book at the
/// end of the file and each order's last status.
fn crossed_blocks(path: &std::path::Path) -> (usize, usize, OrderBook, HashMap<u64, u8>) {
    let crossed = |book: &OrderBook| matches!((book.best_bid(), book.best_ask()), (Some(b), Some(a)) if b >= a);
    let mut book = OrderBook::new();
    let mut last_status = HashMap::new();
    let (mut blocks, mut crossings) = (0, 0);
    for record in Reader::open(path).unwrap() {
        let record = record.unwrap();
        match &record {
            Record::Block(block) => {
                blocks += 1;
                // The files carry no time of receipt: the block time twice.
                assert_eq!(block.local_time_ns, block.time_ns);
                if blocks > 1 {
                    crossings += usize::from(crossed(&book)); // the end of the block before
                }
            }
            Record::Order(order) => {
                last_status.insert(order.oid, order.status.code());
            }
            _ => {}
        }
        book.apply(&record);
    }
    crossings += usize::from(crossed(&book));
    (blocks, crossings, book, last_status)
}

/// The 470 MB free sample of xyz:CL (`tests/samples-large.txt`), with the
/// 00:00 positions: every fill's start position agrees with the rolled one.
#[test]
fn perpetual_positions_xyz_cl() {
    let Some(path) = large_sample(XYZ_CL) else {
        return;
    };
    let mut replay = Replay::open(&path).unwrap();
    let counts = count(&mut replay);
    assert_eq!(
        (
            counts.blocks,
            counts.orders,
            counts.trades,
            counts.positions
        ),
        (947_257, 21_711_000, 36_966, 2_166)
    );
    assert_eq!(replay.accounts().len(), 3_058);
    let book = replay.book();
    assert_eq!(
        (book.best_bid(), book.best_ask()),
        (Some(8_164_100_000), Some(8_164_500_000))
    );
    assert!(replay.tracks_positions());
    assert_eq!(replay.position_mismatches(), 0);
    let mut open: Vec<_> = replay
        .positions()
        .values()
        .filter(|p| p.size != 0)
        .collect();
    open.sort_by_key(|p| std::cmp::Reverse(p.size.unsigned_abs()));
    assert_eq!(open.len(), 2_188);
    let largest = open[0];
    assert_eq!(largest.size, -12_000_000_800_000); // 120,000.008
    assert_eq!(largest.entry_price().map(|p| p / 10_000), Some(928_074));
    assert_eq!(
        replay.address(largest.user_id).unwrap().to_string(),
        "0xebe126adabe1a8f08d3ce53b45e7cc994ca14070"
    );
    let net: i64 = replay.positions().values().map(|p| p.size).sum();
    assert_eq!(net, 0, "every long has a short");
}

#[test]
fn l2_whole_day_with_its_gaps() {
    let Some(path) = sample(L2_BTC) else {
        return;
    };
    let lines = continuity::read(continuity::path_of(&path)).unwrap();
    let mut book = L2Book::new();
    let (mut depth, mut trades, mut gaps, mut clears, mut inside) = (0, 0, 0, 0, 0);
    for event in l2::Reader::open(&path).unwrap().with_continuity(&lines) {
        match event.unwrap() {
            Event::Depth(update) => {
                depth += 1;
                if update.clears_book() {
                    clears += 1;
                } else if !book.is_known() {
                    inside += 1; // a depth update inside a gap: the recorder writes none
                }
                book.apply(&update);
            }
            Event::Trade(_) => trades += 1,
            Event::Gap(gap) => {
                gaps += 1;
                book.apply_gap(&gap);
            }
            other => panic!("unexpected event {other:?}"),
        }
    }
    let kinds = |kind: &str| lines.iter().filter(|l| l.kind == kind).count();
    assert_eq!((gaps, clears), (kinds("gap"), kinds("seed")));
    assert!(gaps > 0 && inside == 0 && book.is_known());
    assert_eq!((depth, trades), EXPECTED_L2);
    assert!(book.best_bid().unwrap().0 < book.best_ask().unwrap().0);

    // The book at 12:00 is the moment's; asked for a moment after the day,
    // book_at gives the file's last book and says the file ended first.
    let noon = UtcDateTime::new(2026, 11, 27, 12, 0, 0, 0)
        .unwrap()
        .to_ticks();
    let reader = || l2::Reader::open(&path).unwrap().with_continuity(&lines);
    let at_noon = reader().book_at(noon, false).unwrap();
    assert!(!at_noon.at_end() && at_noon.time().unwrap() <= noon);
    let after = reader()
        .book_at(noon + 24 * 3600 * 10_000_000, false)
        .unwrap();
    assert!(after.at_end());
    assert_eq!(after.time(), book.time());
    assert_eq!(after.depth(usize::MAX), book.depth(usize::MAX));
}

const EXPECTED_L2: (usize, usize) = (410_373, 405_040);
