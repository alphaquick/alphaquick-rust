# Changelog

## 0.3.3 (2026-12-24)

- **HIP-4 queue order is the exchange's.** At one price of an outcome market
  the orders placed as sells are ahead of the orders placed as buys of the
  other side's book (Hyperliquid's price-side-time priority), whatever their
  arrival. `OrderBook::queue` lists both books in that order (it listed them
  by arrival), `queue_position` counts every order ahead in it (it counted
  only the order's own book, which left out the sells ahead of a buy), new
  `RestingOrder::placed_as_sell`; `queue_of_book` still keeps one book. The
  `book_at` example prints one queue with each order as placed. On the
  outcome markets of 24 November and 23 December 2026 the makers each taker
  order filled were the front of this queue, apart from orders placed later
  in the same block than the taker.
- **Options and Deribit file names.** `names::parse_l2_name` knows the venue
  codes of the L2 Options dataset (`DERIBIT_OPTIONS`, `BINANCE_OPTIONS`,
  `BYBIT_OPTIONS`, `OKX_OPTIONS`) and `DERIBIT`. Before,
  `BTC-25DEC26-100000-C_DERIBIT_OPTIONS_20261208.bin.lz4` read as the
  instrument `BTC-25DEC26-100000-C_DERIBIT` on a venue `OPTIONS`.

## 0.3.2 (2026-12-01)

- `L2Book::at_end()` (set by `l2::Reader::book_at` and `l2::book_at`) and
  `Replay::at_end()`: `true` when the file ran out before the moment asked,
  so the book is the file's last (as of `L2Book::time()`, `Replay::block()`),
  not the moment's. A file cut short between two frames reads without an
  error, and until now nothing said that its book at 12:00 was from hours
  earlier. The examples `book_at`, `hip4` and `positions` say so when it
  happens instead of showing the last book under the moment. `Replay::at_end()`
  stays `false` after an error (a file that ends inside a frame).
- `container::MAX_FRAME_LEN` is 32 MiB (was 1 GiB), the limit of AlphaQuick's
  replay tools: a frame or a block that states more is refused before memory
  is taken for it. The writers' blocks are 256 KiB at most, so every published
  file reads as before; a damaged frame of a few megabytes could make 0.3.1
  allocate up to 1 GiB (255 times its length).
- A perpetual file whose TRADE record has the size `i64::MIN` (only a damaged
  file) no longer panics a debug build of `Replay`; the fuzz test now covers
  perpetual files with extreme positions, sizes and prices.
- Tests: with `ALPHAQUICK_REQUIRE_SAMPLES=1` (`all` for the large one too) a
  sample test whose file is missing fails instead of being skipped; CI sets it.

## 0.3.1 (2026-11-30)

- A file that cannot be opened is named in the error
  (`xyz_CL_HLC_20261124.bin.lz4: No such file or directory`), for data,
  continuity and wallet files; the error is still `Error::Io` with the same
  `io::ErrorKind`.
- `orderlog::Reader` and `Replay` give an `Error::Format` for an L2 file
  (first record a depth update or a trade) instead of an empty replay, and a
  wallet file or a continuity file given as a data file is named as such
  instead of being reported as truncated.
- `l2::GapReason::Shutdown`, the `shutdown` gap reason of the continuity
  files (was `Other`).
- README: pin the crate with `tag = "v0.3.0"`, `cargo doc --open` for the
  reference, sample paths as a download saves them, the continuity file must
  be downloaded with its data file, reading the book at the end of a block.

## 0.3.0 (2026-11-29)

For the order-log files published from 29 November 2026 (positions at 00:00
in every perpetual market's file, a wallet file per day) and the free samples
of 24 and 27 November 2026.

### Order log

- **Positions.** New record `Record::Position` (kind 23, `KIND_POSITION`,
  `POSITION_LEN` 52): an account's position at 00:00 in a perpetual market's
  file, with `user_id`, `margin` (`MARGIN_CROSS`, `MARGIN_ISOLATED`,
  `MARGIN_UNKNOWN`), `leverage`, `size`, `entry_notional`, `iso_raw_usd`,
  `setting_ns`, `entry_price()` and `is_isolated()`. `Replay` follows every
  position through the day in `PERPS` and `HIP3` files: `positions()`,
  `position(user_id)`, `position_mismatches()`, `tracks_positions()`. Each
  `AccountPosition` has `size`, `entry_price()`, `entry_notional()`,
  `realized`, `unrealized(mark)`, `start_unrealized(mark)`,
  `day_pnl(mark, start_mark)`, `start_size`, `start_entry_notional`,
  `margin`, `leverage`, `fills` and `entry_known`; `position_fill` is the
  exchange's entry rule. On the free xyz:CL sample of 24 November 2026 every
  fill's start position agrees with the rolled one, and 2,188 positions are
  open at the end. Spot and HIP-4 files are not rolled: their start
  positions are token balances. `OrderBook::mid()`.
- **System prints** have their own trade kind, `TradeKind::System` (0.2.0:
  `Unknown`); `TradeKind::ALL` has six kinds.
- **Order types** 6 `TRAILING_STOP_MARKET`, 7 `TRAILING_STOP_LIMIT` and
  8 `VAULT_CLOSE`, with their names.
- **Names of the published layout**: one folder per market type in each day,
  `PERPS/BTC_…`, `HIP3/xyz_CL_…`, `SPOT/PURR_USDC_…` and
  `HIP4/<title>_id<outcome id>_…`. `parse_orderlog_name` lets the folder
  decide the type (new: `orderlog_coin_in(folder, stem)`,
  `ORDERLOG_FOLDERS`); `<title>_id<N>` is the outcome `HIP4:<N>` and may be
  longer than 80 characters (titles are never shortened); `outcome_id<N>`
  is a market without a title; `<title>_id<N>_side<S>` is one side's book
  (`#<10N+S>`); `SPOT/pair<N>` and a venue id after a name two markets
  share (`SPOT/HYPE_USDC_232`) read as `@<N>`. Spot files read as their
  tokens (`PURR/USDC`, `HYPE/USDC`). Names of the earlier layout read as
  before.
- **Wallet file**: `names::parse_wallets_name` reads
  `WALLETS_HLC_<YYYYMMDD>.jsonl.lz4`, `names::file_kind` and `detect` give
  `FileKind::Wallets` for it (`LZ4_FRAME_MAGIC`), and the optional feature
  `wallets` adds `wallets::Reader` (the meta line, then one JSON line per
  account).

### L2

- Venue codes from 26 November 2026: `BINANCE_BBO_USDM`,
  `BINANCE_BBO_COINM`, `BINANCE_BBO_SPOT` and `HYPERLIQUID_BBO`, longest
  first (`HYPERLIQUID_bbo`, not a published code, is still read).

### Samples, tests and examples

- The sample tests read the free samples of 24 November 2026 (PURR/USDC
  spot, the Arsenal HIP-4 market, xyz:CL with positions) and of 27 November
  2026 (Hyperliquid BTC L2 with gaps in its continuity file), under their
  folders; `tests/samples.txt` holds the small ones CI downloads,
  `tests/samples-large.txt` the xyz:CL file. The first-build ZEC sample and
  the 1 November and 23 October files are no longer used.
- New examples: `hip4` (a HIP-4 market's description, both books as one
  ladder, the chance, trades by kind) and `positions` (the largest
  positions at a moment). `info` prints the positions of a perpetual file.

## 0.2.0 (2026-11-25)

Changes to follow the current build of the order log (`hyperliquid/hlc_v2/`)
and the L2 recorder used from 26 November 2026.

### Order log

- **Statuses 24 to 28**: `vaultWithdrawalCanceled` (24), `delistedCanceled`
  (26) and `insufficientWeiCanceled` (27) remove the order;
  `perpMaxPositionRejected` (25) and `priorityAloReduceOnlyRejected` (28) are
  rejects. 0.1.0 kept orders cancelled with 24, 26 or 27 in the book: on
  PURR/USDC on 17 November 2026, 279 orders cancelled with 27 stayed and
  crossed the book at the end of 168,217 of its 199,677 blocks (none now).
  New: the `Status` constants, `REMOVING_STATUSES`, `REJECT_STATUSES`.
- Order flags `ORDER_RO_CAP` (0x10), `ORDER_REBUILT` (0x20) and
  `ORDER_SNAPSHOT_FIX` (0x40), and `Order::is_ro_cap`, `is_rebuilt` and
  `is_snapshot_fix`. The docs of 250 to 252 say what each is: most are not
  corrections (rebuilt orders of system accounts, triggered stops that start
  resting, reduce-only cap shrinks, which follow the block's trades with the
  size after them; only those with 0x40 are corrections against a node
  snapshot). The book is applied in file order, as before, which is right for
  the cap shrinks.
- `Trade::is_system_print` and `TRADE_DIRECTION_SYSTEM`: direction override
  3, a trade booked without a match in the book. Leave them out of volume and
  price statistics when comparing with exchange candles.
- HIP-4 outcome files: `OrderBook::queue_position` counts only the orders of
  the order's own side book (`ORDER_SECOND_SIDE`), since an order of one
  book is never ahead of an order of the other; new
  `OrderBook::queue_of_book` and `RestingOrder::on_second_book`. Other files
  never set that flag and are not affected.
- Docs: META dex (`DEX_SPOT`, 254, for spot and HIP-4), asset 65535 and coin
  `HIP4:<id>` in HIP-4 files; BLOCK local time equals the block time (no time
  of receipt is published); the 400 ms limit of queue order (priority fees).
- Names: `HIP4_<id>` without a short name is an outcome market (0.1.0 read
  it as a spot pair); outcome files live in `<day>/hip4/`.

### L2

- **Continuity files and gaps**: new module `continuity` (`read`, `parse`,
  `Line`, `path_of`), reading every line with all its fields, unknown kinds
  and fields included, and leaving out a torn last line.
  `l2::Reader::with_continuity` merges the gaps into the events as
  `Event::Gap(Gap)` (new variant), placed before the first record at or
  after the gap's time and never past the Clear that ends it.
  `L2Book::apply_gap`, `L2Book::apply_event`, `L2Book::is_known` and
  `L2Book::gap`: a book is not known from a gap to the next Clear.
- `book_at` stops at the first depth update after the moment; a trade
  stamped later no longer ends the rebuild early. New `Reader::book_at`, to
  use it with a continuity file.
- Names: the venue `HYPERLIQUID_bbo` (`BTC_HYPERLIQUID_bbo_…` was read as
  the instrument `BTC_HYPERLIQUID` on a venue `bbo`).
- Docs: the trade id is the recorder's number of the trade in the file, not
  the venue's id, and restarts after a recorder restart in files up to
  2026-11-25; only sides 1 and 2 are written (old `LIGHTER` files have 1 on
  every trade); the stale levels of old `BINANCE_USDM` and `ASTER` files and
  what uncrossing does and does not hide; prices and sizes have 6 decimal
  places in files up to 2026-11-25.
- `time::unix_ms_to_ticks` and `ticks_to_unix_ms`.
- The examples read the continuity file next to an L2 file, and `book_at`
  says when the moment is in a gap; for an outcome market it lists the
  queue of each side's book.

## 0.1.0 (2026-11-23)

First version.

- `container`: the frames and blocks of a `.bin.lz4` file, from any `std::io::Read`, and its raw records.
- `l2`: depth updates and trades, the price-level book `L2Book` (with an optional uncross rule), `book_at`.
- `orderlog`: the order-log records, the order-level book `OrderBook` with the queue at every price, and `Replay`, which applies the records, keeps accounts, blocks and the file's description, runs up to a moment and on in steps.
- `outcome`: HIP-4 outcome markets with both books in one file: the market's description, orders as placed, and what each trade did (one book, mint or merge).
- `names`: what a file is, from its name. `time`: ticks, Unix time, calendar dates and fixed-point numbers.
- Examples `info` and `book_at`.
