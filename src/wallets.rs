//! The wallet file of an order-log day (feature `wallets`): every account with
//! a balance at the start of the day.
//!
//! `WALLETS_HLC_<YYYYMMDD>.jsonl.lz4`, next to the day's folders, is one LZ4
//! frame of JSON lines (not the container of the `.bin.lz4` files). The
//! first line describes the file (`"type": "meta"`: the day, the exchange
//! snapshot the values are from, the perpetual dexes and the spot tokens);
//! then one line per account, in address order, with the fields that apply
//! to it: `a` (the address), `perp`, `positions`, `spot`, `referrer`,
//! `fee_rates`, `master`, `subs`, `agents`, `vaults`, `vault`, `leads`. The
//! values are the exchange's last snapshot of all accounts before 00:00 UTC
//! (the meta line's `snapshot_time`, some hours before midnight), not the
//! state at 00:00 itself. See
//! <https://docs.alphaquick.io/data/hyperliquid-order-log#wallets-at-the-start-of-the-day>.
//!
//! This crate has no JSON parser: [`Reader`] gives each line as text, to
//! parse with the JSON crate of your choice (`serde_json::from_str`).
//!
//! A file cut short (an interrupted download) ends in an
//! [`Error::Truncated`], after every whole line before the cut; damaged
//! bytes are an [`Error::Format`].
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
    lines: BufReader<FrameDecoder<Tail<R>>>,
    meta: String,
    failed: bool,
}

/// The source, with the last bytes the frame decoder took from it. An LZ4
/// frame ends with an end mark (four zero bytes, then a 4-byte checksum when
/// the frame has one). The decoder takes a file that stops between two
/// blocks for a whole one, so the reader checks the mark itself.
struct Tail<R> {
    inner: R,
    /// The last eight bytes read (fewer at the start: the rest are zero).
    last: [u8; 8],
    /// Bytes read so far.
    read: u64,
    /// The frame's FLG byte, the fifth of the file.
    flg: u8,
}

impl<R> Tail<R> {
    /// The smallest frame: magic, FLG, BD, header checksum and the end mark.
    const MIN_FRAME: u64 = 11;

    fn ends_with_the_end_mark(&self) -> bool {
        let content_checksum = self.flg & 0x04 != 0;
        let mark = if content_checksum {
            &self.last[..4]
        } else {
            &self.last[4..]
        };
        self.read >= Self::MIN_FRAME && mark == [0u8; 4]
    }
}

impl<R: Read> Read for Tail<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        let bytes = &buffer[..count];
        if self.read <= 4 {
            if let Some(&flg) = bytes.get((4 - self.read) as usize) {
                self.flg = flg;
            }
        }
        if count >= 8 {
            self.last.copy_from_slice(&bytes[count - 8..]);
        } else {
            self.last.rotate_left(count);
            self.last[8 - count..].copy_from_slice(bytes);
        }
        self.read += count as u64;
        Ok(count)
    }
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
        let source = Tail {
            inner: reader,
            last: [0; 8],
            read: 0,
            flg: 0,
        };
        let mut out = Reader {
            lines: BufReader::new(FrameDecoder::new(source)),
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
                if error.kind() == std::io::ErrorKind::UnexpectedEof {
                    Error::truncated(format!("the wallet file is cut short: {error}"))
                } else if error.kind() == std::io::ErrorKind::InvalidData
                    || error.get_ref().is_some()
                {
                    Error::format(format!("not a wallet file, or damaged: {error}"))
                } else {
                    Error::Io(error)
                }
            })?;
            // The decoder is at its end: at the frame's end mark in a whole
            // file. A line without its line end is then a piece of one.
            if (read == 0 || !line.ends_with('\n'))
                && !self.lines.get_ref().get_ref().ends_with_the_end_mark()
            {
                return Err(Error::truncated(
                    "the wallet file ends before the end of its LZ4 frame (an interrupted download?)",
                ));
            }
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
            Err(error) => assert!(matches!(error, Error::Truncated(_)), "{error:?}"),
            Ok(reader) => {
                let last = reader.last().unwrap();
                assert!(matches!(last, Err(Error::Truncated(_))), "{last:?}");
            }
        }
    }

    /// A frame of blocks of 64 KiB, as the wallet files are written, and
    /// where its blocks start; the last number is where the end mark is.
    fn blocks(text: &str) -> (Vec<u8>, Vec<usize>) {
        let info = lz4_flex::frame::FrameInfo::new()
            .block_size(lz4_flex::frame::BlockSize::Max64KB)
            .content_checksum(false);
        let mut encoder = lz4_flex::frame::FrameEncoder::with_frame_info(info, Vec::new());
        encoder.write_all(text.as_bytes()).unwrap();
        let data = encoder.finish().unwrap();
        let mut at = 7; // magic, FLG, BD, header checksum
        let mut starts = Vec::new();
        loop {
            starts.push(at);
            let size = u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
            if size == 0 {
                break;
            }
            at += 4 + (size & 0x7fff_ffff) as usize;
        }
        assert_eq!(at + 4, data.len());
        (data, starts)
    }

    #[test]
    fn a_file_cut_between_two_blocks_is_truncated() {
        // The frame decoder reads a file that stops between two blocks as a
        // shorter file; the missing end mark shows the cut.
        let mut text = String::from("{\"type\": \"meta\", \"date\": 20261124}\n");
        let mut x: u32 = 2_463_534_242;
        for line in 0..12_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            text.push_str(&format!("{{\"a\": \"0x{x:08x}\", \"n\": {line}}}\n"));
        }
        let (whole, starts) = blocks(&text);
        assert!(starts.len() > 3, "{} blocks", starts.len() - 1);
        let lines = |data: &[u8]| {
            let mut read = 0;
            for line in Reader::new(Cursor::new(data.to_vec())).unwrap() {
                match line {
                    Ok(line) => {
                        assert!(line.ends_with('}'), "a piece of a line: {line}");
                        read += 1;
                    }
                    Err(error) => return (read, Some(error)),
                }
            }
            (read, None)
        };
        assert!(matches!(lines(&whole), (12_000, None)));
        let end_mark = *starts.last().unwrap();
        // between two blocks, inside a block's length, at the end mark, inside it
        for cut in [starts[1], starts[2], starts[2] + 2, end_mark, end_mark + 3] {
            let (read, error) = lines(&whole[..cut]);
            assert!(read < 12_000 || cut >= end_mark, "{cut}");
            assert!(
                matches!(error, Some(Error::Truncated(_))),
                "{cut}: {error:?}"
            );
        }
        // inside a block's data
        let (_, error) = lines(&whole[..starts[2] + 100]);
        assert!(matches!(error, Some(Error::Truncated(_))), "{error:?}");
        // with a content checksum the end mark is followed by four more bytes
        let mut encoder = lz4_flex::frame::FrameEncoder::with_frame_info(
            lz4_flex::frame::FrameInfo::new().content_checksum(true),
            Vec::new(),
        );
        encoder.write_all(TEXT.as_bytes()).unwrap();
        let sealed = encoder.finish().unwrap();
        assert!(matches!(lines(&sealed), (2, None)));
        // a last line without its line end, in a whole file, is a line
        assert!(matches!(lines(&file(TEXT.trim_end())), (2, None)));
    }
}
