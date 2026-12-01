//! A HIP-4 outcome (prediction) market: what it is, its two books as one
//! ladder in the first side's prices, the chance it gives, and its trades.
//!
//! ```text
//! cargo run --release --example hip4 -- HIP4/<title>_id<N>_HLC_<day>.bin.lz4 [HH:MM[:SS]] [--levels N]
//! ```
//!
//! A HIP-4 file holds both books of one outcome, written in the first
//! side's terms: an order to buy "No" at 0.86888 is written as an ask at
//! 0.13112 on the second book. The ladder shows each price as the first
//! side's ("Yes 0.13112"), the second side's price beside it ("No 0.86888"),
//! and how many orders of each book rest there.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use alphaquick::orderlog::{OrderBook, Record, Replay};
use alphaquick::outcome::{as_placed, TradeKind, ONE};
use alphaquick::time::{format_fixed, to_f64, UtcDateTime, TICKS_PER_SECOND};
use alphaquick::Side;

const USAGE: &str = "usage: hip4 FILE.bin.lz4 [HH:MM[:SS]] [--levels N]";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut path, mut at, mut levels) = (None, None, 5usize);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--levels" => match args.next().and_then(|n| n.parse().ok()) {
                Some(n) => levels = n,
                None => return usage(),
            },
            _ if path.is_none() => path = Some(arg),
            _ if at.is_none() => at = Some(arg),
            _ => return usage(),
        }
    }
    let Some(path) = path else {
        return usage();
    };
    match run(Path::new(&path), at.as_deref(), levels) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hip4: {error}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// `HH:MM[:SS]` as ticks after midnight.
fn time_of_day(text: &str) -> Option<i64> {
    let parts: Vec<i64> = text
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let (h, m, s) = match parts[..] {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => return None,
    };
    ((0..24).contains(&h) && (0..60).contains(&m) && (0..60).contains(&s))
        .then(|| (h * 3600 + m * 60 + s) * TICKS_PER_SECOND)
}

fn run(path: &Path, at: Option<&str>, levels: usize) -> Result<(), Box<dyn std::error::Error>> {
    let mut replay = Replay::open(path)?;
    // META and OUTCOME come first: read up to the day-start book.
    replay.run_until(0)?;
    if !replay.is_outcome() {
        return Err("not a HIP-4 outcome file with both books (META flag 1)".into());
    }
    let info = replay
        .outcome()
        .cloned()
        .ok_or("the file has no OUTCOME record")?;
    let meta = replay.meta().ok_or("no META record")?.clone();
    let day = UtcDateTime::from_yyyymmdd(meta.day).ok_or("the file's day")?;
    let (yes, no) = (info.sides[0].clone(), info.sides[1].clone());
    println!("{} ({}, {})", info.title, meta.coin, meta.day);
    if !info.question.is_empty() {
        let id = info
            .question_id
            .map_or(String::new(), |q| format!(" (question {q})"));
        println!("  question{id}: {}", info.question);
    }
    println!("  sides: {yes} / {no}; prices below are {yes}'s, as shares of 1");
    if !info.deployer.is_empty() {
        println!("  deployer {} on {}", info.deployer, info.venue);
    }
    match info.settled {
        Some(value) => println!("  settled: {yes} = {value} {}", info.settle_detail),
        None => println!("  not settled when the file was written"),
    }

    // Trades by kind up to the moment (or the end), system prints apart.
    let until = match at {
        Some(text) => {
            day.to_ticks() + time_of_day(text).ok_or_else(|| format!("not a time: {text}"))?
        }
        None => i64::MAX,
    };
    let mut kinds: BTreeMap<TradeKind, (u64, i64)> = BTreeMap::new();
    let mut when = replay.block().map(|b| b.time_ns);
    // Applying the first BLOCK past the moment changes no order: stop there.
    while let Some(record) = replay.next_record()? {
        if let Record::Block(block) = &record {
            if block.time > until {
                break;
            }
            when = Some(block.time_ns);
        }
        if let Record::Trade(trade) = record {
            let kind = replay.last_trade_kind().unwrap_or(TradeKind::Unknown);
            let entry = kinds.entry(kind).or_default();
            entry.0 += 1;
            entry.1 += trade.size;
        }
    }
    let when = when.map_or("-".into(), |ns| {
        UtcDateTime::from_unix_ns(ns as i64).to_string()
    });
    let which = if at.is_none() {
        "the file's last block"
    } else if replay.at_end() {
        "the file's last block: the file ends before the moment asked"
    } else {
        "the last block before the moment"
    };
    println!("\nbook at {when} UTC ({which})");
    ladder(replay.book(), levels, &yes, &no);
    chance(replay.book(), &yes, &no);
    println!("\ntrades up to then (sizes in tokens):");
    for (kind, (count, size)) in &kinds {
        let what = match kind {
            TradeKind::FirstBook => format!("{yes} changed hands"),
            TradeKind::SecondBook => format!("{no} changed hands"),
            TradeKind::Mint => "a buy on each book created a pair".into(),
            TradeKind::Merge => "a sell on each book redeemed a pair".into(),
            TradeKind::System => "system prints (settlements, outcome actions)".into(),
            _ => "maker not in the book".into(),
        };
        println!(
            "  {:<12} {count:>6}  {:>14}  {what}",
            kind.to_string(),
            format_fixed(*size)
        );
    }
    Ok(())
}

/// One row per price, in the first side's terms, with each book's order count.
fn ladder(book: &OrderBook, levels: usize, yes: &str, no: &str) {
    let count = |side: Side, price: i64, second: bool| {
        book.queue_of_book(side, price, second)
            .filter(|o| o.size > 0)
            .count()
    };
    println!(
        "  {:>10} {:>8} {:>8}  {:<9} | {:<9} {:>8} {:>8}  {:>10}",
        format!("{no} price"),
        format!("{yes} ord"),
        format!("{no} ord"),
        format!("{yes} bid"),
        format!("{yes} ask"),
        format!("{yes} ord"),
        format!("{no} ord"),
        format!("{no} price")
    );
    let bids = book.depth(Side::Bid, levels);
    let asks = book.depth(Side::Ask, levels);
    for i in 0..bids.len().max(asks.len()) {
        let left = bids.get(i).map_or(" ".repeat(42), |l| {
            format!(
                "{:>10} {:>8} {:>8}  {:<9}",
                format_fixed(ONE - l.price),
                count(Side::Bid, l.price, false),
                count(Side::Bid, l.price, true),
                format_fixed(l.price)
            )
        });
        let right = asks.get(i).map_or(String::new(), |l| {
            format!(
                "{:<9} {:>8} {:>8}  {:>10}",
                format_fixed(l.price),
                count(Side::Ask, l.price, false),
                count(Side::Ask, l.price, true),
                format_fixed(ONE - l.price)
            )
        });
        println!("  {left} | {right}");
    }
}

/// The chance the market gives the first side, and each book's best prices as placed.
fn chance(book: &OrderBook, yes: &str, no: &str) {
    if let (Some(bid), Some(ask)) = (book.best_bid(), book.best_ask()) {
        println!(
            "\nchance of {yes}: {:.2}% (mid {}, spread {})",
            to_f64(bid + ask) / 2.0 * 100.0,
            format_fixed((bid + ask) / 2),
            format_fixed(ask - bid)
        );
    }
    for (second, name) in [(false, yes), (true, no)] {
        let mut best: [Option<i64>; 2] = [None, None]; // buy, sell, as placed
        for order in book
            .orders()
            .filter(|o| o.on_second_book() == second && o.size > 0)
        {
            let (_, side, price) = as_placed(order.side, order.price, order.flags);
            let slot = &mut best[usize::from(side == Side::Ask)];
            *slot = Some(match (*slot, side) {
                (None, _) => price,
                (Some(p), Side::Bid) => p.max(price),
                (Some(p), Side::Ask) => p.min(price),
            });
        }
        let show = |p: Option<i64>| p.map_or("-".to_string(), format_fixed);
        println!(
            "  {name}'s book: best buy {}, best sell {}",
            show(best[0]),
            show(best[1])
        );
    }
}
