# alphaquick

A Rust library that reads [AlphaQuick](https://alphaquick.io) historical
market data files (`.bin.lz4`): order book depth and trades, tick by tick,
from Binance, Bybit, OKX, Deribit, Hyperliquid, Lighter, Aster, Upbit,
Bithumb and the dYdX archive (L2), and the full Hyperliquid order log (L3),
in which every order carries the account that placed it. Each file holds one
instrument for one UTC day.

- **L2 depth & trades**: every depth update and trade print of one
  instrument for one UTC day, recorded by AlphaQuick from the exchange's own
  feed: spot, perpetuals and dated futures on Binance, Bybit, OKX, Deribit,
  Hyperliquid, Lighter, Aster, Upbit and Bithumb, and dYdX up to 26 October
  2026. The listed options of Deribit, Binance, Bybit and OKX (L2 Options)
  and Hyperliquid L2 History (Hyperliquid's book since April 2023, converted
  from the recordings Hyperliquid publishes itself) are in the same file
  format. File names look like `BTCUSDT_BINANCE_USDM_20261115.bin.lz4`; the
  continuity file next to a file that holds a book (`….continuity.jsonl`)
  says where the feed broke and the book is not known.
- **Hyperliquid order log**: every order and every trade of one Hyperliquid
  instrument for a day, with accounts and queue positions (Level 3), and in
  a perpetual market's file every account's position. This covers main
  perpetuals, HIP-3 markets, spot and HIP-4 outcome markets, one folder per
  type in each day: `PERPS/BTC_HLC_20261124.bin.lz4`, `HIP3/xyz_CL_…`,
  `SPOT/PURR_USDC_…` and `HIP4/<title>_id<outcome id>_…`. Each day also has a
  wallet file, `WALLETS_HLC_<day>.jsonl.lz4` (feature `wallets`).

| Exchange | What the files hold |
|---|---|
| [Binance](https://alphaquick.io/datasets/binance) | USD-M and COIN-M futures and spot: the whole book and every trade; the top of the book (BBO) of every symbol; options |
| [Bybit](https://alphaquick.io/datasets/bybit) | Linear and inverse contracts, top 50 levels a side, and trades; options |
| [OKX](https://alphaquick.io/datasets/okx) | Spot, swaps and dated futures, top 5 levels a side, and trades; options |
| [Deribit](https://alphaquick.io/datasets/deribit) | Perpetuals, dated futures and options: the whole book in 100 ms batches, and every trade except block trades |
| [Hyperliquid](https://alphaquick.io/datasets/hyperliquid) | L2: main perpetuals and the `xyz` HIP-3 markets, top 20 levels a side, every trade, and the top of the book (BBO); Hyperliquid L2 History since April 2023, converted from Hyperliquid's own recordings |
| [Hyperliquid order log](https://alphaquick.io/datasets/hyperliquid-order-log) | L3: every order and trade of perpetuals, HIP-3, spot and HIP-4 markets, with the account behind each order, and a wallet file a day |
| [Lighter](https://alphaquick.io/datasets/lighter) | The whole book, and trades |
| [Aster](https://alphaquick.io/datasets/aster) | The whole book, and trades as the exchange aggregates them |
| [Upbit](https://alphaquick.io/datasets/upbit) | Spot markets in KRW, BTC and USDT: top 30 levels a side, and trades |
| [Bithumb](https://alphaquick.io/datasets/bithumb) | Spot markets in KRW and BTC: top 15 levels a side, and trades |
| [dYdX](https://alphaquick.io/datasets/dydx) | Archive, no longer recorded: 32 markets, the whole book and trades, May 2024 to October 2026 |

Every dataset, with the first and newest day of each feed:
[alphaquick.io/datasets](https://alphaquick.io/datasets). Free with no
account: the [free samples](https://docs.alphaquick.io/data/overview#free-samples)
(see [Examples](#examples)), and one file of the newest whole day of every
feed, drawn anew each day
([how it works](https://docs.alphaquick.io/data/overview#the-newest-day-free-every-day);
the day's files are under `free_files_newest_day` in
[coverage.json](https://alphaquick.io/datasets/coverage.json)). File formats,
guides and the Data API: [docs.alphaquick.io](https://docs.alphaquick.io).

The crate reads the container, decodes the records and rebuilds the books:
a price-level book for L2 files, and an order-level book with the queue at
every price for the order log. Prices and sizes stay integers scaled by 10⁸,
exactly as the files store them. It reads a file one frame at a time, so
memory stays small whatever the file's size: a full replay of the free
sample `xyz_CL_HLC_20261124.bin.lz4` (447 MB, MB of 1024×1024 bytes as on
alphaquick.io; 21.7 million order events, 36,966 trades, every account's
position followed) takes 2.3 s on one core of an Apple-silicon laptop, in 5 MB of memory (the
Python package: 26.5 s).

The only dependency is [`lz4_flex`](https://crates.io/crates/lz4_flex), and
the crate has no unsafe code. Minimum Rust version: 1.81. The optional
feature `wallets` adds `lz4_flex`'s frame decoder (and its `twox-hash`).

## Install

```toml
[dependencies]
alphaquick = "0.3"
# with the wallet file reader:
# alphaquick = { version = "0.3", features = ["wallets"] }
```

or `cargo add alphaquick` (`cargo add alphaquick --features wallets`). The
crate is on [crates.io](https://crates.io/crates/alphaquick) and its API
reference on [docs.rs](https://docs.rs/alphaquick); [CHANGELOG.md](CHANGELOG.md)
says what each version changed. Every release is also a tag of this
repository (`v0.3.5`), for a git dependency:
`alphaquick = { git = "https://github.com/alphaquick/alphaquick-rust", tag = "v0.3.5" }`.

## Quick start

The paths below are file names as a download saves them, read from the
current directory: a sample saved from its link (see [Examples](#examples))
has no folder, and a file the catalogue's download script fetches sits in
its day's folder (`20261124/SPOT/PURR_USDC_HLC_20261124.bin.lz4`). Give the
path where the file is on your disk; the crate reads the market type from
the name alone too.

### L2 depth & trades

```rust,no_run
use alphaquick::l2::{self, Event};
use alphaquick::{continuity, L2Book};

fn main() -> alphaquick::Result<()> {
    let data = "BTC_HYPERLIQUID_20261127.bin.lz4";
    // Where the feed broke: BTC_HYPERLIQUID_20261127.continuity.jsonl
    let lines = continuity::read(continuity::path_of(data))?;
    let mut book = L2Book::new();
    let mut trades = 0;
    for event in l2::Reader::open(data)?.with_continuity(&lines) {
        match event? {
            Event::Depth(update) => book.apply(&update),
            Event::Gap(gap) => book.apply_gap(&gap), // not known until the next Clear
            Event::Trade(_) => trades += 1,
            _ => {} // kinds a later version may add
        }
    }
    println!("{trades} trades");
    println!("best bid {:?}, best ask {:?}", book.best_bid(), book.best_ask());
    if !book.is_known() {
        println!("the file ends in a gap: that book is out of date");
    }
    Ok(())
}
```

A `gap` line of the continuity file means the feed broke: the data file then
holds no depth updates until the next Clear (a fresh copy of the book), only
trades, so a rebuilt book stays frozen at its last state.
`Reader::with_continuity` merges the gaps into the events (`Event::Gap`),
each between the Clears the continuity file's seed lines describe: after
every depth update of that stretch, and before the first trade at or after
the gap's time. `L2Book::is_known()` is `false` from a gap to the next
Clear. Read the book as the venue's only when
`book.is_consistent() && book.is_known()`. Without the continuity file a
reader cannot tell a stale book from a current one: download it with its
data file (the catalogue's download script, aria2 file and URL list fetch
both; a link in the browser gives only the data file), or `continuity::read`
fails with `…continuity.jsonl: No such file or directory`. It gives every
line with all its fields, and accepts a last line the recorder was still
writing. Gap reasons are `l2::GapReason`: `disconnect`, `sequence`,
`unparsable`, `shutdown`, `delisted` (the venue no longer lists the
instrument: no data was lost), `aws_recording_gap` (Hyperliquid L2 History:
a break in the recording Hyperliquid publishes), and `Other` for any other.

Not every file has a continuity file, and not every loss is marked:

- A file with trades alone has none (the HIP-3 and spot files of Hyperliquid
  L2 History, for example), nor have AlphaQuick's own recordings of days
  before 31 July 2026.
- AlphaQuick's own recordings mark gaps from 26 November 2026. Earlier files
  have seed lines only, even where data is missing, so `is_known()` stays
  `true` in them.
- A recorder that stopped without closing its files leaves no gap line: a
  `snapshot` seed after the first line of a file can mean a restart, with
  the book unknown from the last record before it.

`Reader::book_at(ticks, uncross)` (or `l2::book_at(reader, ticks, uncross)`
for the data file alone) gives the book at a moment; check `book.gap()`
before you present it as the book at that moment. When the file has no depth
update after the moment, `book.at_end()` is `true` and the book is the file's
last, as of `book.time()`, which can be well before the moment: the book did
not change again that day, or the file is a preview or was cut short. Trades
whose price or
volume is not positive are skipped, as the format says; the reader's
`include_non_market(true)` keeps them. A trade's `trade_id` is its number
in the file, given by the recorder, not the venue's trade id.

#### Files up to 25 November 2026

AlphaQuick's own recordings (L2 Depth & Trades) up to that day were written
by the previous recorder. (Hyperliquid L2 History has the same file names for
its perpetuals and none of these limits: keep the two datasets in separate
folders.)

- **`BINANCE_USDM` and `ASTER` books are not reliable**: the venues' depth
  diffs were applied without their snapshot and sequence procedure, so levels
  that should have been removed stay, and the rebuilt book is crossed.
  `L2Book::with_uncross(true)` (as Depth Replay does) hides the crossed part
  near the touch, but stale levels deeper in the book remain. Files from
  26 November 2026 are sequence-checked and seeded again after every gap.
- Prices and sizes have **6 decimal places** (digits beyond 10⁻⁶ were cut
  off); from 26 November 2026 they are exact.
- The trade number starts again at 1 after each recorder restart, so it can
  repeat within a file. `LIGHTER` files mark every trade as a buy (side 1).
- Trades can be repeated: the recent trades a venue sends when a connection
  opens were recorded again after each reconnect (`HYPERLIQUID`, `DYDX`,
  `UPBIT`, `BITHUMB`, `LIGHTER`).
- `BITHUMB` depth updates from 29 June 2026 carry no usable time (it decodes
  to a date far outside the day; trade times are right), so `book_at` cannot
  place a moment in those files: apply the records in file order instead.
- The continuity files have no `gap` lines: lost messages were not detected.
  Days before 31 July 2026 have no continuity file at all, and their files
  hold no Clear: the rebuilt book starts empty and fills as levels change.

### Hyperliquid order log

```rust,no_run
use alphaquick::orderlog::{Record, Replay};
use alphaquick::time::{format_fixed, UtcDateTime, TICKS_PER_SECOND};
use alphaquick::Side;

fn main() -> alphaquick::Result<()> {
    let mut replay = Replay::open("PURR_USDC_HLC_20261124.bin.lz4")?;

    // The book at 12:00 UTC ...
    let midnight = UtcDateTime::from_yyyymmdd(20261124).unwrap().to_ticks();
    replay.run_until(midnight + 12 * 3600 * TICKS_PER_SECOND)?;
    let book = replay.book();
    if let Some(best) = book.best_bid() {
        println!("best bid {}", format_fixed(best));
        for order in book.queue(Side::Bid, best).take(3) {
            let address = replay.address(order.user_id).map_or("?".into(), |a| a.to_string());
            println!("  {} {address}", format_fixed(order.size));
        }
    }

    // ... then on to the end, record by record.
    let mut trades = 0;
    while let Some(record) = replay.next_record()? {
        if let Record::Trade(_) = record {
            trades += 1;
        }
    }
    println!("{trades} trades after 12:00");
    Ok(())
}
```

`Replay` applies the format's rules for rebuilding the book, record by record
in file order, keeps the accounts, the current block and the file's
description, and can be run on in steps: each `run_until`, `run` or
`next_record` continues where the last one stopped. `run_until` stops before
the first BLOCK later than the moment, except the file's first BLOCK (the
seed block the day-start orders follow), so a moment before the day gives the
day-start book. When the file has no block after the moment, `replay.at_end()`
is `true` and the book is the file's last, as of `replay.block()`, which can
be well before the moment: a file holds only the blocks in which something
happened to the instrument. Orders filled down to size 0, which stay listed
until their removal later in the same block, are not counted by `depth` and
`queue_position`.

A file that ends inside a frame (an interrupted download) is an
`Error::Truncated`, given after every record before the cut; damaged bytes
are an `Error::Format`. A file cut exactly between two frames reads as a
shorter file without an error: `at_end()` and the time of its last block (or
last book update, `L2Book::time()`) show how far it reaches, and the SHA-256
or size of a download shows whether it is whole.

The book is the exchange's at the end of each block, not between the
records of one block (an open and a trade of the same block are not in
chain order). To sample it once per block while you go record by record,
read `replay.book()` when `next_record` returns a `Record::Block`: the
BLOCK record does not change the book, so it is then the book at the end of
the block before. `Block::time_ns` is that block's time; every record's
`time` is its block's, in ticks (`time::ticks_to_unix_ns`,
`UtcDateTime::from_ticks`).

- The statuses that remove an order are `orderlog::REMOVING_STATUSES` (1, 2,
  9, 13, 15, 17, 18, 19, 20, 22, 24, 26, 27 and the converter's 250).
- Codes 250 to 252 are written by AlphaQuick's converter where the node logs
  nothing for a change the exchange made; their flags say why: a rebuilt
  order of a system account (251 with `ORDER_REBUILT`), a triggered stop or
  take-profit that starts resting, as a limit order at its price or the
  unfilled rest of a market order (251 with neither `ORDER_REBUILT` nor
  `ORDER_SNAPSHOT_FIX`; the order's own flags stay), a reduce-only cap
  shrink after the block's trades (252 with `ORDER_RO_CAP`), or a rare
  correction against a node snapshot (`ORDER_SNAPSHOT_FIX`).
- `Trade::is_system_print()`: a trade booked without a match in the book
  (HIP-4 settlements and outcome actions, the settlement of a delisted
  market, lending-pool liquidations, vault nettings, auto-deleveraging and
  positions taken over by Hyperliquid's liquidator). Hyperliquid's candles
  do not count them: leave them out of volume and price statistics if you
  compare with those. The aggregated L2 view inside an order-log file
  (`l2::Reader`) includes them without a mark.
- Queue order is the order of the open events. It is exact except among
  orders at the same price placed within 400 ms of each other, where
  Hyperliquid's priority fees can put a later post-only order first (the fee
  is not in the data). HIP-4 markets allow no priority fees.
- `Block::local_time_ns` equals the block time: the files carry no time of
  receipt, so add your own feed delay to model when data could be seen.

- Order types 6 to 8: `OrderType::TRAILING_STOP_MARKET`,
  `TRAILING_STOP_LIMIT` (a triggered one behaves like a stop market or stop
  limit) and `VAULT_CLOSE` (the exchange closing a position as an account
  leaves a vault; a reduce-only Ioc that never rests).

#### Positions

A perpetual market's file (`PERPS`, `HIP3`) holds every account's position at
00:00 UTC (`Record::Position`: size, entry notional, margin mode, leverage),
and every trade carries both accounts' position before it. `Replay` rolls
each position through the fills with the exchange's entry rule
(`orderlog::position_fill`):

```rust,no_run
use alphaquick::orderlog::Replay;
use alphaquick::time::format_fixed;

fn main() -> alphaquick::Result<()> {
    let mut replay = Replay::open("xyz_CL_HLC_20261124.bin.lz4")?;
    replay.run()?;
    let mid = replay.book().mid().unwrap_or_default();
    let mut open: Vec<_> = replay.positions().values().filter(|p| p.size != 0).collect();
    open.sort_by_key(|p| std::cmp::Reverse(p.size.unsigned_abs()));
    for p in open.iter().take(3) {
        println!(
            "{} at {} unrealized {:?} realized {}",
            format_fixed(p.size),
            p.entry_price().map_or("-".into(), format_fixed),
            p.unrealized(mid),
            format_fixed(p.realized)
        );
    }
    assert_eq!(replay.position_mismatches(), 0); // every fill's start position agrees
    Ok(())
}
```

`Replay::positions()` maps each account id to an `AccountPosition`: `size`,
`entry_price()`, `entry_notional()`, `realized` (since 00:00),
`unrealized(mark)`, `day_pnl(mark, start_mark)`, `start_size`, `margin`,
`leverage`, `fills`; sizes, prices and PnL ×10⁸, before fees and funding
(`fills` is a count, `leverage` a plain number, `margin` a code). An account
is known by its id in the file; `replay.address(id)` gives its address, and
`replay.accounts()` (id → address) finds the id of an address. The files hold no
mark price: `OrderBook::mid()` is a fair one. Each fill's start position is
checked against the rolled one (`position_mismatches()`, 0 on the free
xyz:CL sample: 2,166 positions at 00:00, 2,188 at the end, the largest a
short of 120,000 at 92.8074). Spot and HIP-4 files are not rolled
(`tracks_positions()` is `false`): their start positions are token balances.
Perpetual files published before 29 November 2026 have no POSITION records;
an account that held a position before its first fill there has
`entry_known == false` until it goes flat or changes side, and no `day_pnl`
for the day (its closings before that are not in `realized`).

#### HIP-4 outcome markets

For a HIP-4 outcome market with both books in one file (META flag 1, coin
`HIP4:<outcome id>`, file `<title>_id<outcome id>_HLC_<day>.bin.lz4` in the
day's `HIP4/` folder), `replay.last_trade_kind()` says whether a trade
exchanged tokens on one book, minted a pair or merged one, or was a system
print (`TradeKind::System`: a settlement or outcome action), and
`outcome::as_placed` turns an order back into the side and price it was
placed at. Both books share the price levels and the queue at each price,
in Hyperliquid's price-side-time order: the orders placed as sells are ahead
of the orders placed as buys, each group by arrival (at a bid the second
side's sells, then the first side's buys; at an ask the first side's sells,
then the second side's buys). `queue` lists it, `queue_position` counts every
order ahead in it, and `queue_of_book` keeps one book's orders.

### Lower levels

- `orderlog::Reader` and `l2::Reader` iterate over the decoded records;
  `OrderBook` and `L2Book` can be fed by hand.
- `container::Blocks` and `container::RawRecords` give the decompressed
  blocks and the raw records, for record kinds of your own. A frame or a
  block longer than `container::MAX_FRAME_LEN` (32 MiB; the writers' blocks
  are 256 KiB at most) is refused as damaged before memory is taken for it.
- `names` reads file names (`parse_l2_name`, `parse_orderlog_name`,
  `parse_wallets_name`), `detect` tells the dataset from a file's first
  bytes (a wallet file is `FileKind::Wallets`), and `time` converts
  the 100 ns ticks the records use. For an order-log path the folder says the
  market type (`PERPS`, `HIP3`, `SPOT`, `HIP4`); a bare name is read by its
  shape (`<title>_id<N>` is the outcome `HIP4:<N>`, `<dex>_<COIN>` with the
  dex in lower case a HIP-3 market, `<BASE>_<QUOTE>` a spot pair, anything
  else a perpetual). The name is a label to read: a spot file reads as its
  tokens (`HYPE/USDC`), and the venue's own id (`@107`) is the coin of the
  file's META record (`replay.meta()`, `Meta::coin`); the day's index
  `INSTRUMENTS_HLC_<day>.json` is not among the files the catalogue offers,
  and a file never needs it. A HIP-4 title is
  written with `22:50` as `2250`, `$` left out and every other run of
  characters but letters, digits and dots inside numbers as `-`, never
  shortened. Names the converter can write but no published day holds read
  too: `<title>_id<N>_side<S>` (one side's book, `#<10N+S>`), `SPOT/pair<N>`
  and a venue id after a name two markets share (`SPOT/HYPE_USDC_232` is
  `@232`).
- `continuity` reads continuity files: `read`, `parse`, `Line::parse`.
- `wallets` (feature `wallets`): `wallets::Reader` reads the day's wallet
  file, `WALLETS_HLC_<day>.jsonl.lz4` (one LZ4 frame of JSON lines: every
  account with a balance at the start of the day, as of the exchange's last
  snapshot before 00:00 UTC, with its balances, sub-accounts, agents,
  vaults, referrer and fee rates): `meta()` is the first line, and each
  item an account's line as JSON text, for the JSON crate of your choice.
  A wallet file cut short ends in an `Error::Truncated`.

## Examples

Run them in a clone of this repository, with the path of a sample on your
disk (here the samples are in `~/Downloads`, as their links save them):

```sh
# What a file holds: counts, time range, the positions, the book at the end
cargo run --release --example info -- ~/Downloads/PURR_USDC_HLC_20261124.bin.lz4

# The book at 12:00 UTC on the file's day, ten levels, the first five orders at each best price
cargo run --release --example book_at -- ~/Downloads/PURR_USDC_HLC_20261124.bin.lz4 12:00 --levels 10 --queue 5

# A HIP-4 market: its description, both books as one ladder, the chance, trades by kind
cargo run --release --example hip4 -- ~/Downloads/2026-2027-UEFA-Champions-League-winner-Arsenal_id1481_HLC_20261124.bin.lz4 12:00

# The largest positions of a perpetual market at 12:00
cargo run --release --example positions -- ~/Downloads/xyz_CL_HLC_20261124.bin.lz4 12:00 --top 5

# An L2 file, with its continuity file next to it
cargo run --release --example book_at -- ~/Downloads/BTC_HYPERLIQUID_20261127.bin.lz4 01:02:20 --levels 5
```

`info` and `book_at` work with L2 and order-log files. For an L2 file they
read the continuity file next to it when there is one, and `book_at` says so
when the moment is in a gap (the last command above is in one). `book_at`,
`hip4` and `positions` also say when the file holds nothing after the moment
asked (a quiet market, a preview, a file cut short): the book shown is then
the file's last. The free
samples to try them on (no account needed; the folder in each name is where
the file is on alphaquick.io, a download from the link is saved without it):

| File | What | Size |
|---|---|---|
| [`SPOT/PURR_USDC_HLC_20261124.bin.lz4`](https://alphaquick.io/api/data/samples/hyperliquid-orderlog/SPOT/PURR_USDC_HLC_20261124.bin.lz4) | order log, PURR/USDC spot, 24 Nov 2026 | 15 MB |
| [`HIP4/2026-2027-UEFA-Champions-League-winner-Arsenal_id1481_HLC_20261124.bin.lz4`](https://alphaquick.io/api/data/samples/hyperliquid-orderlog/HIP4/2026-2027-UEFA-Champions-League-winner-Arsenal_id1481_HLC_20261124.bin.lz4) | order log, a HIP-4 market, both books | 1 MB |
| [`HIP3/xyz_CL_HLC_20261124.bin.lz4`](https://alphaquick.io/api/data/samples/hyperliquid-orderlog/HIP3/xyz_CL_HLC_20261124.bin.lz4) | order log, xyz:CL (HIP-3), with the 00:00 positions | 470 MB |
| [`PERPS/BTC_HLC_20261124.bin.lz4`](https://alphaquick.io/api/data/samples/hyperliquid-orderlog/PERPS/BTC_HLC_20261124.bin.lz4) | order log, BTC perpetual, with the 00:00 positions | 3.2 GB |
| [`BTC_HYPERLIQUID_20261127.bin.lz4`](https://alphaquick.io/api/data/samples/l2-depth-trades/BTC_HYPERLIQUID_20261127.bin.lz4) and its [continuity file](https://alphaquick.io/api/data/samples/l2-depth-trades/BTC_HYPERLIQUID_20261127.continuity.jsonl) | L2, Hyperliquid BTC | 11 MB |
| [`BTC_HYPERLIQUID_BBO_20261127.bin.lz4`](https://alphaquick.io/api/data/samples/l2-depth-trades/BTC_HYPERLIQUID_BBO_20261127.bin.lz4) and its [continuity file](https://alphaquick.io/api/data/samples/l2-depth-trades/BTC_HYPERLIQUID_BBO_20261127.continuity.jsonl) | L2, Hyperliquid BTC best bid and offer | 16 MB |
| [`BTC-USDT-SWAP_OKX_20261127.bin.lz4`](https://alphaquick.io/api/data/samples/l2-depth-trades/BTC-USDT-SWAP_OKX_20261127.bin.lz4) and its [continuity file](https://alphaquick.io/api/data/samples/l2-depth-trades/BTC-USDT-SWAP_OKX_20261127.continuity.jsonl) | L2, OKX BTC-USDT-SWAP | 84 MB |
| [`SOLUSDT_BINANCE_USDM_20261127.bin.lz4`](https://alphaquick.io/api/data/samples/l2-depth-trades/SOLUSDT_BINANCE_USDM_20261127.bin.lz4) and its [continuity file](https://alphaquick.io/api/data/samples/l2-depth-trades/SOLUSDT_BINANCE_USDM_20261127.continuity.jsonl) | L2, Binance USDⓈ-M SOLUSDT | 216 MB |
| [`SOLUSDT_BINANCE_BBO_USDM_20261127.bin.lz4`](https://alphaquick.io/api/data/samples/l2-depth-trades/SOLUSDT_BINANCE_BBO_USDM_20261127.bin.lz4) and its [continuity file](https://alphaquick.io/api/data/samples/l2-depth-trades/SOLUSDT_BINANCE_BBO_USDM_20261127.continuity.jsonl) | L2, Binance USDⓈ-M SOLUSDT best bid and offer | 129 MB |

Sizes in MB of 10⁶ bytes. Downloads of samples are limited to 30 an hour per
address.

## Formats

- [L2 Depth & Trades History](https://docs.alphaquick.io/data/l2-depth-trades): the container and the L2 records
- [Hyperliquid Order Log History](https://docs.alphaquick.io/data/hyperliquid-order-log): the order-log records, codes, outcome markets and the rules for rebuilding the book
- [Code examples](https://docs.alphaquick.io/data/examples): other languages and tools

The same reader for Python: [alphaquick-python](https://github.com/alphaquick/alphaquick-python).

## Tests

```sh
cargo test --all-features
```

The unit tests write small synthetic files. The tests in `tests/samples.rs`
read the free sample files listed in `tests/samples.txt` (PURR/USDC, the
Arsenal HIP-4 market, Hyperliquid BTC L2 and its continuity file: 27 MB) and
`tests/samples-large.txt` (xyz:CL, 470 MB), with their URLs and SHA-256, and
run when `ALPHAQUICK_SAMPLES_DIR` names a directory that holds them under
their folders:

```sh
cat tests/samples.txt | while read -r sum name url; do
  mkdir -p "samples/$(dirname "$name")" && curl -fsSL -o "samples/$name" "$url"
done
awk 'NF { print $1 "  samples/" $2 }' tests/samples.txt | shasum -a 256 -c -
ALPHAQUICK_SAMPLES_DIR=samples cargo test --release
```

(`samples/` is in `.gitignore`.) If you already have the samples without
their folders, link them into that layout (`samples/hyperliquid-orderlog/SPOT/`,
`…/HIP4/`, `…/HIP3/`, `samples/l2-depth-trades/`) instead of downloading
them again. Each sample test is skipped when its file is missing, and a
skipped test still reports `ok`: run with `-- --nocapture` to see the
`skipped:` lines, or set `ALPHAQUICK_REQUIRE_SAMPLES=1` (`all` to require the
large sample too) to make a missing sample fail its test, as CI does.
`spot_order_log_purr_usdc`, `run_until_applies_blocks_and_runs_on_in_steps`,
`hip4_outcome_market_with_both_books` and `l2_whole_day_with_its_gaps` read
the small samples, `perpetual_positions_xyz_cl` the xyz:CL file.

## Releasing

A release is the version in `Cargo.toml` and `Cargo.lock`, its entry in
`CHANGELOG.md` and the tag `v<version>`. `cargo publish` from that tag uploads
it to crates.io, where a version can not be replaced; `cargo publish --dry-run`
first packages the crate and builds the package without uploading it.

## License

MIT, see [LICENSE](LICENSE).
