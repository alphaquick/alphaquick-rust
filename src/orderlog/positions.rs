//! Positions in a perpetual market's file, followed through the day.

use crate::time::SCALE;

use super::MARGIN_UNKNOWN;

/// One fill on a position, as the exchange does it.
///
/// `size` and `delta` are signed ×10⁸ (`delta` positive for a buy), `price`
/// ×10⁸, and `entry` the entry notional in the exchange's own integer, ×10⁶
/// of the collateral (a POSITION record's `entry_notional / 100`). Returns
/// `(size, entry, closed)` after the fill, `closed` being the part of the old
/// position the fill closed (×10⁸, not signed).
///
/// Adding to a position adds the fill's notional, rounded down; reducing it
/// keeps the entry price, scaling the notional by the remaining fraction in
/// 64-bit floating point as the exchange does; going through zero starts a
/// new entry at the fill price.
///
/// ```
/// use alphaquick::orderlog::position_fill;
/// const P: i64 = 100_000_000;
/// // long 3 at 101 (entry 303 ×10⁶), sell 1 at 200: long 2, entry still 101
/// assert_eq!(position_fill(3 * P, 303_000_000, -P, 200 * P), (2 * P, 202_000_000, P));
/// ```
pub fn position_fill(size: i64, entry: i64, delta: i64, price: i64) -> (i64, i64, i64) {
    let new = size.saturating_add(delta);
    let notional = |sz: i64| -> i64 {
        let value = i128::from(price) * i128::from(sz.unsigned_abs()) / 10_000_000_000;
        i64::try_from(value).unwrap_or(i64::MAX)
    };
    let (entry, closed) = if size == 0 || (size > 0) == (delta > 0) {
        (entry.saturating_add(notional(delta)), 0)
    } else if delta.unsigned_abs() <= size.unsigned_abs() {
        let ratio = new.unsigned_abs() as f64 / size.unsigned_abs() as f64;
        (
            (entry as f64 * ratio).floor() as i64,
            delta.unsigned_abs() as i64,
        )
    } else {
        (notional(new), size.unsigned_abs() as i64)
    };
    (new, if new != 0 { entry } else { 0 }, closed)
}

/// One account's position in a perpetual market, followed through the day
/// by [`super::Replay`] ([`super::Replay::positions`]).
///
/// Sizes, prices and money are integers ×10⁸ (money in the market's
/// collateral, USDC for the main dex). PnL is before fees and funding,
/// which the files do not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AccountPosition {
    /// Account id.
    pub user_id: u32,
    /// The position ×10⁸, signed: positive long, negative short.
    pub size: i64,
    /// The exchange's entry notional, ×10⁶.
    entry: i64,
    /// Realized PnL since 00:00 ×10⁸: (fill price − entry price) × closed
    /// size for a long, the opposite for a short, summed (Hyperliquid's
    /// closed PnL). Closings made while the entry was not known
    /// ([`AccountPosition::entry_known`]) are not in it.
    pub realized: i64,
    /// The position at 00:00 ×10⁸ (its POSITION record; 0 without one).
    pub start_size: i64,
    /// Its entry notional at 00:00 ×10⁸.
    pub start_entry_notional: i64,
    /// From the POSITION record: [`super::MARGIN_CROSS`],
    /// [`super::MARGIN_ISOLATED`] or [`super::MARGIN_UNKNOWN`].
    pub margin: u8,
    /// From the POSITION record, 0 when none is stored.
    pub leverage: u16,
    /// Fills since 00:00.
    pub fills: u32,
    /// `false` when the entry is not known: the file has no POSITION
    /// records (perpetual files published before 29 November 2026) and the
    /// account held a position before its first fill, or a fill's start
    /// position disagreed with the rebuilt one (never in a published file).
    /// It is known again once the position goes flat or through zero; the
    /// day's PnL ([`AccountPosition::day_pnl`]) stays unknown.
    pub entry_known: bool,
    /// `false` once the entry was not known at some time of the day: the
    /// day's realized PnL is then incomplete.
    day_known: bool,
}

impl AccountPosition {
    /// A position of `size` with an entry notional ×10⁸ (as a POSITION record holds it).
    pub fn new(user_id: u32, size: i64, entry_notional: i64, margin: u8, leverage: u16) -> Self {
        AccountPosition {
            user_id,
            size,
            entry: entry_notional.div_euclid(100),
            realized: 0,
            start_size: size,
            start_entry_notional: entry_notional,
            margin,
            leverage,
            fills: 0,
            entry_known: true,
            day_known: true,
        }
    }

    /// A flat account with no POSITION record.
    pub fn flat(user_id: u32) -> Self {
        AccountPosition::new(user_id, 0, 0, MARGIN_UNKNOWN, 0)
    }

    /// The entry notional ×10⁸: the exchange's ×10⁶ integer times 100.
    pub fn entry_notional(&self) -> i64 {
        self.entry.saturating_mul(100)
    }

    /// The entry price ×10⁸ (rounded down), or `None` when flat or not known.
    pub fn entry_price(&self) -> Option<i64> {
        if self.size == 0 || !self.entry_known {
            return None;
        }
        let value =
            i128::from(self.entry) * 100 * i128::from(SCALE) / i128::from(self.size.unsigned_abs());
        i64::try_from(value).ok()
    }

    /// Unrealized PnL ×10⁸ at a mark price ×10⁸ (the files hold no mark
    /// price: take the book's [`super::OrderBook::mid`]); `None` when the
    /// entry is not known.
    pub fn unrealized(&self, mark: i64) -> Option<i64> {
        if !self.entry_known {
            return None;
        }
        Some(pnl(self.size, self.entry_notional(), mark))
    }

    /// The 00:00 position's unrealized PnL ×10⁸ at a mark price (the 00:00
    /// mark). In a file without POSITION records the 00:00 entry is not
    /// known ([`AccountPosition::start_entry_notional`] is 0), and this is
    /// the position's whole value at the mark, not a PnL.
    pub fn start_unrealized(&self, mark: i64) -> i64 {
        pnl(self.start_size, self.start_entry_notional, mark)
    }

    /// PnL since 00:00 ×10⁸: realized + unrealized at `mark` − unrealized of
    /// the 00:00 position at `start_mark`. `None` when the entry is not
    /// known now, or was not known at some time of the day (a file without
    /// POSITION records, for an account that held a position before its
    /// first fill): the day's realized PnL is then incomplete, also after
    /// [`AccountPosition::entry_known`] is `true` again.
    pub fn day_pnl(&self, mark: i64, start_mark: i64) -> Option<i64> {
        if !self.day_known {
            return None;
        }
        let now = self.unrealized(mark)?;
        Some(
            self.realized
                .saturating_add(now)
                .saturating_sub(self.start_unrealized(start_mark)),
        )
    }

    /// Apply one fill: `delta` ×10⁸ signed (positive for a buy), `price` ×10⁸.
    pub fn fill(&mut self, delta: i64, price: i64) {
        let (old_size, old_entry) = (self.size, self.entry);
        let (size, entry, closed) = position_fill(old_size, old_entry, delta, price);
        self.size = size;
        self.entry = entry;
        self.fills = self.fills.saturating_add(1);
        if closed != 0 && self.entry_known {
            // the entry notional the closed part carried, as the exchange removed it
            let removed = old_entry
                - if delta.unsigned_abs() <= old_size.unsigned_abs() {
                    entry
                } else {
                    0
                };
            let sign: i128 = if old_size > 0 { 1 } else { -1 };
            let value = sign
                * (i128::from(price) * i128::from(closed)
                    - i128::from(removed) * 100 * i128::from(SCALE));
            let value = value.div_euclid(i128::from(SCALE));
            self.realized = self
                .realized
                .saturating_add(i64::try_from(value).unwrap_or(0));
        }
        if !self.entry_known && (size == 0 || (old_size > 0) != (size > 0)) {
            self.entry_known = true; // flat, or a new entry at the fill price
        }
    }

    /// Start again from a trade's start position, with the entry not known.
    pub(crate) fn reset_to(&mut self, size: i64) {
        self.size = size;
        self.entry = 0;
        self.entry_known = false;
        self.day_known = false;
    }
}

/// size × mark − sign × entry, ×10⁸, rounded down.
fn pnl(size: i64, entry_notional: i64, mark: i64) -> i64 {
    if size == 0 {
        return 0;
    }
    let value = (i128::from(size) * i128::from(mark)).div_euclid(i128::from(SCALE));
    let sign: i128 = if size > 0 { 1 } else { -1 };
    i64::try_from(value - sign * i128::from(entry_notional)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    const P: i64 = SCALE;

    #[test]
    fn the_exchange_rule() {
        assert_eq!(position_fill(0, 0, 3 * P, 101 * P), (3 * P, 303_000_000, 0));
        assert_eq!(
            position_fill(3 * P, 303_000_000, -P, 200 * P),
            (2 * P, 202_000_000, P)
        );
        assert_eq!(
            position_fill(2 * P, 202_000_000, -5 * P, 50 * P),
            (-3 * P, 150_000_000, 2 * P)
        );
        assert_eq!(position_fill(-3 * P, 150_000_000, 3 * P, 1), (0, 0, 3 * P));
    }

    #[test]
    fn realized_and_unrealized() {
        let mut long = AccountPosition::new(1, 2 * P, 200 * P, 1, 5);
        long.fill(P, 110 * P);
        assert_eq!(
            (long.size, long.entry_notional(), long.entry_price()),
            (3 * P, 310 * P, Some(10_333_333_333))
        );
        long.fill(-3 * P / 2, 120 * P);
        assert_eq!(
            (long.size, long.entry_notional(), long.realized),
            (3 * P / 2, 155 * P, 25 * P)
        );
        let mut short = AccountPosition::new(2, -2 * P, 200 * P, 0, 20);
        short.fill(3 * P / 2, 120 * P);
        assert_eq!((short.entry_notional(), short.realized), (50 * P, -30 * P));
        short.fill(P, 90 * P);
        assert_eq!(
            (short.size, short.entry_price(), short.realized),
            (P / 2, Some(90 * P), -25 * P)
        );
        assert_eq!(short.unrealized(100 * P), Some(5 * P));
        assert_eq!(short.start_unrealized(110 * P), -20 * P);
        assert_eq!(short.day_pnl(100 * P, 100 * P), Some(-20 * P));
        let mut lost = AccountPosition::flat(3);
        lost.reset_to(4 * P);
        assert_eq!((lost.entry_price(), lost.unrealized(P)), (None, None));
        lost.fill(-4 * P, P);
        assert!(lost.entry_known && lost.size == 0 && lost.realized == 0);
        // The closing was not counted: the day's PnL stays unknown, though
        // the entry is known again.
        assert_eq!((lost.unrealized(P), lost.day_pnl(P, P)), (Some(0), None));
        lost.fill(2 * P, 3 * P);
        assert_eq!(
            (lost.unrealized(4 * P), lost.day_pnl(4 * P, P)),
            (Some(2 * P), None)
        );
    }
}
