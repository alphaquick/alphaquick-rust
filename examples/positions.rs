//! The largest positions of a perpetual market at a moment of the day.
//!
//! ```text
//! cargo run --release --example positions -- HIP3/xyz_CL_HLC_20261124.bin.lz4 [HH:MM[:SS]] [--top N]
//! ```
//!
//! A perpetual market's file (`PERPS`, `HIP3`) holds every account's
//! position at 00:00 (POSITION records); the replay rolls each through the
//! fills with the exchange's entry rule. Unrealized PnL is at the book's mid
//! (the files hold no mark price), before fees and funding.

use std::path::Path;
use std::process::ExitCode;

use alphaquick::orderlog::Replay;
use alphaquick::time::{format_fixed, UtcDateTime, TICKS_PER_SECOND};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut path, mut at, mut top) = (None, None, 10usize);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--top" => match args.next().and_then(|n| n.parse().ok()) {
                Some(n) => top = n,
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
    match run(Path::new(&path), at.as_deref(), top) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("positions: {error}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: positions FILE.bin.lz4 [HH:MM[:SS]] [--top N]");
    ExitCode::from(2)
}

fn money(value: Option<i64>) -> String {
    value.map_or_else(|| "-".into(), |v| format!("{:.2}", v as f64 / 1e8))
}

fn run(path: &Path, at: Option<&str>, top: usize) -> Result<(), Box<dyn std::error::Error>> {
    let mut replay = Replay::open(path)?;
    replay.run_until(0)?; // META and the day-start book
    let day = replay.meta().map(|m| m.day).ok_or("no META record")?;
    if !replay.tracks_positions() {
        return Err(
            "positions are followed in perpetual files only (PERPS, HIP3); in a spot or \
                    HIP-4 file a trade's start position is the account's token balance"
                .into(),
        );
    }
    match at {
        Some(text) => {
            let clock: Vec<i64> = text
                .split(':')
                .map(|p| p.parse().ok())
                .collect::<Option<_>>()
                .ok_or_else(|| format!("not a time: {text}"))?;
            let seconds = match clock[..] {
                [h, m] => h * 3600 + m * 60,
                [h, m, s] => h * 3600 + m * 60 + s,
                _ => return Err(format!("not a time: {text}").into()),
            };
            let start = UtcDateTime::from_yyyymmdd(day)
                .ok_or("the file's day")?
                .to_ticks();
            replay.run_until(start + seconds * TICKS_PER_SECOND)?;
        }
        None => replay.run()?,
    }
    let when = replay.block().map_or("-".into(), |b| {
        UtcDateTime::from_unix_ns(b.time_ns as i64).to_string()
    });
    let mid = replay.book().mid();
    let mut open: Vec<_> = replay
        .positions()
        .values()
        .filter(|p| p.size != 0)
        .collect();
    open.sort_by_key(|p| (std::cmp::Reverse(p.size.unsigned_abs()), p.user_id));
    let longs = open.iter().filter(|p| p.size > 0).count();
    println!(
        "{} at {when} UTC: {} positions open, {longs} long and {} short; mid {}",
        replay.meta().map_or("", |m| m.coin.as_str()),
        open.len(),
        open.len() - longs,
        mid.map_or("-".into(), format_fixed)
    );
    if at.is_some() && replay.at_end() {
        println!("(that is the file's last block: the file holds none after the moment asked)");
    }
    println!(
        "fills whose start position differs from the rebuilt one: {}",
        replay.position_mismatches()
    );
    println!(
        "{:<6} {:>14} {:>12} {:>16} {:>16}  account",
        "side", "size", "entry", "unrealized", "realized today"
    );
    for p in open.iter().take(top) {
        println!(
            "{:<6} {:>14} {:>12} {:>16} {:>16}  {}",
            if p.size > 0 { "long" } else { "short" },
            format_fixed(p.size.abs()),
            p.entry_price().map_or("-".into(), format_fixed),
            money(mid.and_then(|m| p.unrealized(m))),
            money(Some(p.realized)),
            replay
                .address(p.user_id)
                .map_or("?".into(), |a| a.to_string())
        );
    }
    Ok(())
}
