//! Records applied in order, with the state a reader needs.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use super::{AccountPosition, Address, Block, Meta, OrderBook, Reader, Record, Trade, DEX_SPOT};
use crate::error::Result;
use crate::outcome::{trade_kind, OutcomeInfo, TradeKind};

/// Read an order-log file and keep its [`OrderBook`] up to date.
///
/// Each record is applied to the book as it is read. Alongside the book the
/// replay keeps the file's [`Meta`], the [`OutcomeInfo`] of an outcome file
/// with both books, the accounts seen so far, the current [`Block`] and, for
/// each trade of an outcome market, its [`TradeKind`] (read from the book
/// before the trade changed it).
///
/// A replay runs on in steps: [`Replay::run_until`], then a later
/// `run_until`, [`Replay::run`] or [`Replay::next_record`], each continue
/// where the previous call stopped. Nothing is read twice or skipped, and the
/// end state is that of a single full run.
///
/// The book is the exchange's at the end of each block, not between the
/// records of one block: there it can still hold an order the exchange had
/// already removed, and can be crossed. Read prices and queues when
/// [`Replay::next_record`] returns a [`Record::Block`] (the book is then as
/// the block before left it) or after [`Replay::run_until`], which always
/// stops at the end of a block.
///
/// After an error (a truncated or damaged file) the replay reads no further:
/// later calls return `Ok(None)` or `Ok(())` as at the end of a file, and
/// [`Replay::at_end`] stays `false`.
///
/// ```no_run
/// use alphaquick::orderlog::{Record, Replay};
/// use alphaquick::outcome::TradeKind;
///
/// let mut replay = Replay::open("2026-2027-UEFA-Champions-League-winner-Arsenal_id1481_HLC_20261124.bin.lz4")?;
/// let mut mints = 0;
/// while let Some(record) = replay.next_record()? {
///     if let Record::Trade(_) = record {
///         if replay.last_trade_kind() == Some(TradeKind::Mint) {
///             mints += 1;
///         }
///     }
/// }
/// println!("{mints} mints");
/// # Ok::<(), alphaquick::Error>(())
/// ```
///
/// ## Positions
///
/// In a perpetual market's file (`PERPS`, `HIP3`: META `dex` not 254) the
/// replay also follows every account's position ([`Replay::positions`]): it
/// starts from the POSITION records at 00:00 and applies every fill, system
/// prints too, with the exchange's entry rule ([`super::position_fill`]).
/// Each TRADE carries both accounts' position before it; a disagreement
/// with the rebuilt position is counted ([`Replay::position_mismatches`], 0
/// on every published file) and the account goes on from the trade's figure
/// with its entry not known. In spot and HIP-4 files a trade's start position
/// is a token balance, not a position, and nothing is followed.
///
/// ```no_run
/// use alphaquick::orderlog::Replay;
///
/// let mut replay = Replay::open("xyz_CL_HLC_20261124.bin.lz4")?;
/// replay.run()?;
/// let mid = replay.book().mid().unwrap_or(0);
/// let mut open: Vec<_> = replay.positions().values().filter(|p| p.size != 0).collect();
/// open.sort_by_key(|p| std::cmp::Reverse(p.size.unsigned_abs()));
/// for p in open.iter().take(3) {
///     println!("{} {:?} {:?} {:?}", p.size, p.entry_price(), p.unrealized(mid), replay.address(p.user_id));
/// }
/// # Ok::<(), alphaquick::Error>(())
/// ```
///
/// ## Removals written before a trade
///
/// The trade kind needs the maker order's flags. Current files write an
/// order's fills before the event that removes it, but older files could
/// write an order's removal (for example `canceled`) before a trade of that
/// order in the same block, so the replay keeps the flags of the orders
/// removed in the current block and uses them when the maker is no longer in
/// the book. The book itself is applied in file order, which is also what
/// the reduce-only cap shrinks need: they follow the block's trades and
/// carry the size after them.
#[derive(Debug)]
pub struct Replay<R> {
    reader: Reader<R>,
    book: OrderBook,
    meta: Option<Meta>,
    outcome: Option<OutcomeInfo>,
    accounts: HashMap<u32, Address>,
    block: Option<Block>,
    last_trade_kind: Option<TradeKind>,
    outcome_file: bool,
    /// Read but not applied: the BLOCK at which `run_until` stopped.
    pending: Option<Record>,
    /// Order id → flags of the orders removed in the current block.
    removed_in_block: HashMap<u64, u8>,
    positions: HashMap<u32, AccountPosition>,
    position_mismatches: u64,
    tracks_positions: bool,
    /// The file has POSITION records.
    seeded: bool,
    /// The reader gave its last record: the end of the file was reached
    /// without an error.
    exhausted: bool,
    /// Reading failed (a truncated or damaged file): nothing more is read.
    failed: bool,
}

impl Replay<BufReader<File>> {
    /// Open a file.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Replay::from_reader(Reader::open(path)?))
    }
}

impl<R: Read> Replay<R> {
    /// Replay from any byte source.
    pub fn new(reader: R) -> Self {
        Replay::from_reader(Reader::new(reader))
    }

    /// Replay the records of a [`Reader`].
    pub fn from_reader(reader: Reader<R>) -> Self {
        Replay {
            reader,
            book: OrderBook::new(),
            meta: None,
            outcome: None,
            accounts: HashMap::new(),
            block: None,
            last_trade_kind: None,
            outcome_file: false,
            pending: None,
            removed_in_block: HashMap::new(),
            positions: HashMap::new(),
            position_mismatches: 0,
            tracks_positions: false,
            seeded: false,
            exhausted: false,
            failed: false,
        }
    }

    /// Read the next record, apply it, and return it; `None` at the end of
    /// the file. While the record is in your hands, [`Replay::book`] is the
    /// book as it stands after it.
    pub fn next_record(&mut self) -> Result<Option<Record>> {
        let Some(record) = self.read()? else {
            return Ok(None);
        };
        self.apply(&record);
        Ok(Some(record))
    }

    /// Read on to the end of the file.
    pub fn run(&mut self) -> Result<()> {
        while let Some(record) = self.read()? {
            self.apply(&record);
        }
        Ok(())
    }

    /// Read on up to a moment (ticks, see [`crate::time`]): stop before the
    /// first BLOCK record later than `until`, other than the first BLOCK of
    /// the file. The book is then as it stood at that moment.
    ///
    /// Files start with META (and OUTCOME, in an outcome file with both
    /// books) and the seed BLOCK the day starts from, followed by the
    /// day-start SNAPORDERs and POSITIONs, each account's USER record right
    /// before the first record that names it; the first BLOCK and everything
    /// up to the next one is always applied, so a moment before the day
    /// starts gives the day-start book, never an empty one.
    ///
    /// Blocks are the clock: every other record carries the time of its
    /// block, and only BLOCK records decide where to stop. The BLOCK read
    /// past the moment is kept and applied first by the next call.
    ///
    /// When the file holds no BLOCK later than `until`, every record is
    /// applied and [`Replay::at_end`] is `true`: the book is the file's
    /// last, as of [`Replay::block`]. That can be well before the moment
    /// asked: a file holds only the blocks in which something happened to
    /// the instrument, so a quiet market's last block is long before the end
    /// of the day, and a preview or a file cut short ends early.
    pub fn run_until(&mut self, until: i64) -> Result<()> {
        while let Some(record) = self.read()? {
            // The first block of the file is the seed block the day starts
            // from, and the day-start book follows it: never stop there.
            let later_block = matches!(record, Record::Block(ref block) if block.time > until);
            if later_block && self.block.is_some() {
                self.pending = Some(record);
                break;
            }
            self.apply(&record);
        }
        Ok(())
    }

    fn read(&mut self) -> Result<Option<Record>> {
        if let Some(record) = self.pending.take() {
            return Ok(Some(record));
        }
        if self.failed {
            return Ok(None);
        }
        match self.reader.next().transpose() {
            Ok(None) => {
                self.exhausted = true;
                Ok(None)
            }
            Ok(record) => Ok(record),
            Err(error) => {
                self.failed = true;
                Err(error)
            }
        }
    }

    fn apply(&mut self, record: &Record) {
        match record {
            Record::Order(order) => {
                if self.outcome_file && order.status.removes_order() {
                    if let Some(gone) = self.book.get(order.oid) {
                        self.removed_in_block.insert(gone.oid, gone.flags);
                    }
                }
                self.book.apply_order(order);
            }
            Record::Trade(trade) => {
                if self.outcome_file {
                    let maker = self.maker_flags(trade);
                    self.last_trade_kind = Some(trade_kind(trade.flags, trade.taker_side, maker));
                } else if self.tracks_positions {
                    self.fill_positions(trade);
                }
                self.book.apply_trade(trade);
            }
            Record::Block(block) => {
                self.block = Some(*block);
                self.removed_in_block.clear();
            }
            Record::SnapOrder(snap) => self.book.apply_snap(snap),
            Record::User(user) => {
                self.accounts.insert(user.user_id, user.address);
            }
            Record::Meta(meta) => {
                self.outcome_file = meta.is_outcome();
                self.tracks_positions = meta.dex != DEX_SPOT && !self.outcome_file;
                self.meta = Some(meta.clone());
            }
            Record::Outcome(outcome) => self.outcome = Some(outcome.info()),
            Record::Position(position) => {
                if self.tracks_positions {
                    self.seeded = true;
                    self.positions.insert(
                        position.user_id,
                        AccountPosition::new(
                            position.user_id,
                            position.size,
                            position.entry_notional,
                            position.margin,
                            position.leverage,
                        ),
                    );
                }
            }
        }
    }

    fn fill_positions(&mut self, trade: &Trade) {
        let taker_buys = trade.taker_side.is_bid();
        let same = trade.maker_user_id == trade.taker_user_id;
        let sides = [
            (trade.maker_user_id, trade.maker_position, !taker_buys),
            (trade.taker_user_id, trade.taker_position, taker_buys),
        ];
        for (second, (user_id, start, buys)) in sides.into_iter().enumerate() {
            let seeded = self.seeded;
            let position = self.positions.entry(user_id).or_insert_with(|| {
                let mut fresh = AccountPosition::flat(user_id);
                if start != 0 && !seeded {
                    // a file without POSITION records: the position before
                    // the first fill is known, its entry is not
                    fresh.reset_to(start);
                    fresh.start_size = start;
                }
                fresh
            });
            // both start positions are from before the trade
            let start = if second == 1 && same {
                position.size
            } else {
                start
            };
            if position.size != start {
                self.position_mismatches += 1;
                position.reset_to(start);
            }
            // a size of i64::MIN (only in a damaged file) has no negative
            let delta = if buys {
                trade.size
            } else {
                trade.size.saturating_neg()
            };
            position.fill(delta, trade.price);
        }
    }

    fn maker_flags(&self, trade: &Trade) -> Option<u8> {
        if !trade.has_maker_oid() {
            return None;
        }
        match self.book.get(trade.maker_oid) {
            Some(maker) => Some(maker.flags),
            None => self.removed_in_block.get(&trade.maker_oid).copied(),
        }
    }
}

impl<R> Replay<R> {
    /// The book as it stands.
    pub fn book(&self) -> &OrderBook {
        &self.book
    }

    /// The book, giving up the replay.
    pub fn into_book(self) -> OrderBook {
        self.book
    }

    /// The file's META record, once read.
    pub fn meta(&self) -> Option<&Meta> {
        self.meta.as_ref()
    }

    /// `true` once a META record says the file holds both books of a HIP-4
    /// outcome market.
    pub fn is_outcome(&self) -> bool {
        self.outcome_file
    }

    /// The outcome market's description, once its OUTCOME record is read.
    pub fn outcome(&self) -> Option<&OutcomeInfo> {
        self.outcome.as_ref()
    }

    /// The accounts seen so far: account id → address.
    pub fn accounts(&self) -> &HashMap<u32, Address> {
        &self.accounts
    }

    /// The address of an account id, or `None` when it has not been seen.
    pub fn address(&self, user_id: u32) -> Option<Address> {
        self.accounts.get(&user_id).copied()
    }

    /// Perpetual files: every account with a POSITION record or a fill so
    /// far, account id → position (flat ones included: they keep their
    /// realized PnL). Empty in spot and HIP-4 files.
    pub fn positions(&self) -> &HashMap<u32, AccountPosition> {
        &self.positions
    }

    /// One account's position (perpetual files), or `None` when it has
    /// neither a POSITION record nor a fill yet.
    pub fn position(&self, user_id: u32) -> Option<&AccountPosition> {
        self.positions.get(&user_id)
    }

    /// Fills whose start position differed from the rebuilt one (0 on every
    /// published file).
    pub fn position_mismatches(&self) -> u64 {
        self.position_mismatches
    }

    /// `true` once a META record says the file is a perpetual market's
    /// (dex not 254, not an outcome market), whose positions are followed.
    pub fn tracks_positions(&self) -> bool {
        self.tracks_positions
    }

    /// The current block: the last BLOCK record applied.
    pub fn block(&self) -> Option<&Block> {
        self.block.as_ref()
    }

    /// `true` once every record of the file has been read and applied.
    ///
    /// After [`Replay::run_until`] it means the file holds no BLOCK later
    /// than the moment asked: the book is the file's last, as of
    /// [`Replay::block`], which can be well before that moment. In a whole
    /// file nothing happened to the instrument after that block; in a
    /// preview or a file cut exactly between two frames, the file does not
    /// show what changed after. It stays `false` after an error: a truncated
    /// or damaged file was not read to its end.
    pub fn at_end(&self) -> bool {
        self.exhausted && self.pending.is_none()
    }

    /// What the last trade applied did, in an outcome file with both books;
    /// `None` in other files and before the first trade. A system print
    /// ([`Trade::is_system_print`]: a settlement or an outcome action) is
    /// [`TradeKind::System`].
    pub fn last_trade_kind(&self) -> Option<TradeKind> {
        self.last_trade_kind
    }
}

impl<R: Read> Iterator for Replay<R> {
    type Item = Result<Record>;

    /// The same as [`Replay::next_record`]. A `for` loop holds the replay, so
    /// to look at the book inside the loop use `while let Some(record) =
    /// replay.next_record()?` instead.
    fn next(&mut self) -> Option<Self::Item> {
        self.next_record().transpose()
    }
}
