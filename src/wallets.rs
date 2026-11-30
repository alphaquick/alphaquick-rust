//! The wallet file of an order-log day (feature `wallets`): every account with
//! a balance at 00:00 UTC.
//!
//! `WALLETS_HLC_<YYYYMMDD>.jsonl.lz4`, next to the day's folders, is one LZ4
//! frame of JSON lines (not the container of the `.bin.lz4` files). The
//! first line describes the file (`"type": "meta"`: the day, the exchange
//! snapshot the values are from, the perpetual dexes and the spot tokens);
//! then one line per account, in address order, with the fields that apply
//! to it: `a` (the address), `perp`, `positions`, `spot`, `referrer`,
//! `fee_rates`, `master`, `subs`, `agents`, `vaults`, `vault`, `leads`. See
//! <https://docs.alphaquick.io/data/hyperliquid-order-log#wallets-at-the-start-of-the-day>.
//!
//! This crate has no JSON parser: [`Reader`] gives each line as text, to
//! parse with the JSON crate of your choice (`serde_json::from_str`).
//!
//! ```no_run
//! use alphaquick::wallets::Reader;
//!
//! let mut wallets = Reader::open("WALLETS_HLC_20261124.jsonl.lz4")?;
//! println!("{}", wallets.meta());
//! let mut accounts = 0;
//! for line in &mut wallets {
//!     let _json: String = line?;
//!     accounts += 1;
//! }
//! println!("{accounts} accounts");
//! # Ok::<(), alphaquick::Error>(())
//! ```

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use lz4_flex::frame::FrameDecoder;

use crate::error::{open_file, Error, Result};

/// The lines of a wallet file: [`Reader::meta`], then one account per
/// [`Iterator::next`]. After an error the iterator ends.
pub struct Reader<R: Read> {
    lines: BufReader<FrameDecoder<R>>,
    meta: String,
    failed: bool,
}

impl Reader<BufReader<File>> {
    /// Open a wallet file and read its meta line.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Reader::new(BufReader::new(open_file(path.as_ref())?))
    }
}

impl<R: Read> Reader<R> {
    /// Read a wallet file from any byte source; its meta line is read first.
    /// A source that is not an LZ4 frame, or whose first line is not the
    /// meta line, is an [`Error::Format`].
    pub fn new(reader: R) -> Result<Self> {
        let mut out = Reader {
            lines: BufReader::new(FrameDecoder::new(reader)),
            meta: String::new(),
            failed: false,
        };
        let meta = out
            .read_line()?
            .ok_or_else(|| Error::format("the wallet file is empty"))?;
        if !meta.contains("\"type\"") || !meta.contains("\"meta\"") {
            return Err(Error::format(
                "the wallet file does not start with its meta line",
            ));
        }
        out.meta = meta;
        Ok(out)
    }

    /// The first line, the file's description, as JSON text.
    pub fn meta(&self) -> &str {
        &self.meta
    }

    fn read_line(&mut self) -> Result<Option<String>> {
        loop {
            let mut line = String::new();
            let read = self.lines.read_line(&mut line).map_err(|error| {
                if error.kind() == std::io::ErrorKind::InvalidData
                    || error.kind() == std::io::ErrorKind::UnexpectedEof
                    || error.get_ref().is_some()
                {
                    Error::format(format!(
                        "not a wallet file, or damaged or cut short: {error}"
                    ))
                } else {
                    Error::Io(error)
                }
            })?;
            if read == 0 {
                return Ok(None);
            }
            let trimmed = line.trim_end_matches(['\n', '\r']);
            if !trimmed.trim().is_empty() {
                return Ok(Some(trimmed.to_owned()));
            }
        }
    }
}

impl<R: Read> Iterator for Reader<R> {
    type Item = Result<String>;

    /// The next account, as one line of JSON text.
    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        match self.read_line() {
            Ok(line) => line.map(Ok),
            Err(error) => {
                self.failed = true;
                Some(Err(error))
            }
        }
    }
}

impl<R: Read> std::fmt::Debug for Reader<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader").field("meta", &self.meta).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn file(text: &str) -> Vec<u8> {
        let mut encoder = lz4_flex::frame::FrameEncoder::new(Vec::new());
        encoder.write_all(text.as_bytes()).unwrap();
        encoder.finish().unwrap()
    }

    const TEXT: &str = "{\"type\": \"meta\", \"date\": 20261124}\n{\"a\": \"0x00\"}\n\n{\"a\": \"0x01\", \"positions\": 2}\n";

    #[test]
    fn lines_after_the_meta_line() {
        let mut reader = Reader::new(Cursor::new(file(TEXT))).unwrap();
        assert_eq!(reader.meta(), "{\"type\": \"meta\", \"date\": 20261124}");
        let lines: Vec<String> = (&mut reader).map(|l| l.unwrap()).collect();
        assert_eq!(
            lines,
            vec!["{\"a\": \"0x00\"}", "{\"a\": \"0x01\", \"positions\": 2}"]
        );
    }

    #[test]
    fn damaged_files() {
        assert!(matches!(
            Reader::new(Cursor::new(b"not lz4 at all".to_vec())),
            Err(Error::Format(_))
        ));
        assert!(matches!(
            Reader::new(Cursor::new(file("{\"a\": 1}\n"))),
            Err(Error::Format(_))
        ));
        let whole = file(&TEXT.repeat(50));
        let cut = whole[..whole.len() - 7].to_vec();
        // cut short: refused at the start, or the last line is an error
        match Reader::new(Cursor::new(cut)) {
            Err(error) => assert!(matches!(error, Error::Format(_)), "{error:?}"),
            Ok(reader) => {
                let last = reader.last().unwrap();
                assert!(matches!(last, Err(Error::Format(_))), "{last:?}");
            }
        }
    }
}
