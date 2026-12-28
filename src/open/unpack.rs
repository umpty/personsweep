//! Compressed streams: gzip, bzip2, xz and zstd, also several behind each other
//! as programs that append write them.

use std::io::{self, Read};

use flate2::bufread::{DeflateDecoder, GzDecoder};
use lzma_rust2::{LzmaReader, XzReader};
use ruzstd::decoding::errors::FrameDecoderError;
use ruzstd::decoding::{FrameDecoder, StreamingDecoder};

use super::bzip2::Bzip2;
use super::format::Format;
use crate::memory::{Lease, Share};
use crate::window::Window;

/// Memory for a stream of bzip2.
const BZIP2_MEMORY: u64 = 5 << 20;

type Zstd<R> = Box<StreamingDecoder<Window<R>, FrameDecoder>>;

/// One compressed stream.
enum Member<R: Read> {
    Gzip(Box<GzDecoder<Window<R>>>),
    Bzip2(Bzip2<R>),
    /// This one goes on with the next stream by itself.
    Xz(Box<XzReader<Window<R>>>),
    Zstd(Zstd<R>),
    Deflate(DeflateDecoder<Window<R>>),
    Lzma(Box<LzmaReader<Window<R>>>),
    /// Between two streams, or behind the last one.
    None(Option<Window<R>>),
}

/// Gives what is in a compressed stream, and in those that follow it.
pub(super) struct Unpacked<R: Read> {
    member: Member<R>,
    /// Whether another stream can follow.
    can_go_on: bool,
    share: Share,
    /// The memory of the stream that is open.
    lease: Option<Lease>,
}

fn damaged(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl<R: Read> Unpacked<R> {
    pub(super) fn new(window: Window<R>, share: &Share) -> Self {
        Self {
            member: Member::None(Some(window)),
            can_go_on: true,
            share: share.clone(),
            lease: None,
        }
    }

    /// The content of a file in a zip archive, by the number of its method. Nothing
    /// when that is not known.
    pub(super) fn of_method(
        method: u16,
        size: u64,
        inner: R,
        share: &Share,
    ) -> io::Result<Option<Self>> {
        let mut window = Window::new(inner);
        let mut lease = None;
        let member = match method {
            8 => Member::Deflate(DeflateDecoder::new(window)),
            12 => {
                lease = Some(share.take(BZIP2_MEMORY)?);
                Member::Bzip2(Bzip2::new(window))
            }
            14 => {
                // Two bytes of version, two of length and five of settings.
                let header = window.peek(9)?.to_vec();
                if header.len() < 9 || header[2..4] != [5, 0] {
                    return Err(damaged("a wrong header"));
                }
                window.skip(9);
                let dictionary = u32::from_le_bytes([header[5], header[6], header[7], header[8]]);
                let needed = lzma_rust2::lzma_get_memory_usage_by_props(dictionary, header[4])?;
                lease = Some(share.take(u64::from(needed) << 10)?);
                let reader = LzmaReader::new_with_props(window, size, header[4], dictionary, None)?;
                Member::Lzma(Box::new(reader))
            }
            93 | 95 => Member::None(Some(window)),
            _ => return Ok(None),
        };
        Ok(Some(Self {
            member,
            can_go_on: matches!(method, 93 | 95),
            share: share.clone(),
            lease,
        }))
    }

    /// Goes to the next stream, or returns false behind the last one.
    fn next(&mut self) -> io::Result<bool> {
        let mut window = match std::mem::replace(&mut self.member, Member::None(None)) {
            Member::Gzip(decoder) => decoder.into_inner(),
            Member::Bzip2(decoder) => decoder.into_inner(),
            Member::Xz(_) | Member::Deflate(_) | Member::Lzma(_) | Member::None(None) => {
                return Ok(false);
            }
            Member::Zstd(decoder) => {
                let (window, decoder) = decoder.into_parts();
                let expected = decoder.get_checksum_from_data();
                if expected.is_some() && expected != decoder.get_calculated_checksum() {
                    return Err(damaged("a wrong sum"));
                }
                window
            }
            Member::None(Some(window)) => window,
        };
        if !self.can_go_on {
            return Ok(false);
        }
        // Zeros behind the end are padding, such as those of a tape.
        let is_first = window.passed() == 0;
        while !is_first && window.next()? == Some(0) {
            let zeros = window.ready().iter().take_while(|byte| **byte == 0).count();
            window.skip(zeros);
        }
        self.lease = None;
        let start = window.peek(64)?;
        if start.is_empty() {
            return Ok(false);
        }
        let skipped = match start {
            [0x50..=0x5f, 0x2a, 0x4d, 0x18, length @ ..] if length.len() >= 4 => Some(
                8 + u64::from(u32::from_le_bytes([
                    length[0], length[1], length[2], length[3],
                ])),
            ),
            _ => None,
        };
        if let Some(length) = skipped {
            // A frame with notes of the program that packed it.
            if io::copy(&mut (&mut window).take(length), &mut io::sink())? < length {
                return Err(damaged("no end"));
            }
            self.member = Member::None(Some(window));
            return Ok(true);
        }
        let format = Format::of(start);
        let needed = match format {
            Format::Bzip2 => BZIP2_MEMORY,
            Format::Xz => xz_memory(start),
            Format::Zstd => zstd_memory(start),
            _ => 0,
        };
        self.lease = Some(self.share.take(needed)?);
        self.member = match format {
            Format::Gzip => Member::Gzip(Box::new(GzDecoder::new(window))),
            Format::Bzip2 => Member::Bzip2(Bzip2::new(window)),
            Format::Xz => {
                // A later stream can say that it needs more than this first one.
                let limit = u32::try_from(needed >> 10).unwrap_or(u32::MAX);
                Member::Xz(Box::new(XzReader::new_mem_limit(window, true, limit)))
            }
            Format::Zstd => Member::Zstd(Box::new(
                StreamingDecoder::new(window).map_err(|error| too_large(&error))?,
            )),
            _ => return Err(damaged("something else behind the end")),
        };
        Ok(true)
    }
}

/// The memory for a stream of xz by its first header: the last setting of its last
/// filter is the size of the dictionary.
fn xz_memory(start: &[u8]) -> u64 {
    const USUAL: u64 = 64 << 20;
    let property = || {
        let header = start.get(12..)?;
        let (count, flags) = (header.get(1)? & 3, header.get(1)?);
        let mut at = 2;
        let skip = |at: &mut usize| {
            while header.get(*at)? & 0x80 != 0 {
                *at += 1;
            }
            *at += 1;
            Some(())
        };
        for flag in [0x40, 0x80] {
            if flags & flag != 0 {
                skip(&mut at)?;
            }
        }
        for _ in 0..count {
            skip(&mut at)?;
            at += 1 + usize::from(*header.get(at)?);
        }
        (header.get(at..at + 2)? == [0x21, 1]).then(|| header.get(at + 2).copied())?
    };
    let dictionary = property().map_or(USUAL, |property| {
        let property = u64::from(property.min(40));
        (2 | property & 1) << (property / 2 + 11)
    });
    dictionary + (1 << 20)
}

/// The memory for a frame of zstd by its header: how far back it looks, twice
/// because what is kept grows by copying.
fn zstd_memory(start: &[u8]) -> u64 {
    let window = match start {
        [_, _, _, _, flags, window, ..] if flags & 0x20 == 0 => {
            let base = 1_u64 << (10 + (window >> 3));
            base + base / 8 * u64::from(window & 7)
        }
        [_, _, _, _, flags, rest @ ..] => {
            let id = [0, 1, 2, 4][usize::from(flags & 3)];
            let length = [1, 2, 4, 8][usize::from(flags >> 6)];
            let size = rest.get(id..id + length).unwrap_or_default();
            size.iter()
                .rev()
                .fold(0, |sum, byte| sum << 8 | u64::from(*byte))
        }
        _ => 0,
    };
    // The library itself refuses more than this.
    window.min(128 << 20) * 2
}

fn too_large(error: &FrameDecoderError) -> io::Error {
    match error {
        FrameDecoderError::WindowSizeTooBig { .. } => io::ErrorKind::OutOfMemory.into(),
        _ => damaged("a wrong header"),
    }
}

impl<R: Read> Read for Unpacked<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        loop {
            let count = match &mut self.member {
                Member::Gzip(decoder) => decoder.read(into)?,
                Member::Bzip2(decoder) => decoder.read(into)?,
                Member::Xz(decoder) => decoder.read(into)?,
                Member::Zstd(decoder) => decoder.read(into)?,
                Member::Deflate(decoder) => decoder.read(into)?,
                Member::Lzma(decoder) => decoder.read(into)?,
                Member::None(_) => 0,
            };
            if count > 0 {
                return Ok(count);
            }
            if !self.next()? {
                return Ok(0);
            }
        }
    }
}
