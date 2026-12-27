//! Compressed streams: gzip, bzip2, xz and zstd, also several behind each other
//! as programs that append write them.

use std::io::{self, Read};

use flate2::bufread::{DeflateDecoder, GzDecoder};
use lzma_rust2::{LzmaReader, XzReader};
use ruzstd::decoding::errors::FrameDecoderError;
use ruzstd::decoding::{FrameDecoder, StreamingDecoder};

use super::bzip2::Bzip2;
use super::format::Format;
use crate::window::Window;

/// Memory for one xz stream in KiB, more than the highest level needs.
const XZ_MEMORY: u32 = 256 << 10;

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
}

fn damaged(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl<R: Read> Unpacked<R> {
    pub(super) fn new(window: Window<R>) -> Self {
        Self {
            member: Member::None(Some(window)),
            can_go_on: true,
        }
    }

    /// The content of a file in a zip archive, by the number of its method.
    pub(super) fn of_method(method: u16, size: u64, inner: R) -> Option<Self> {
        let mut window = Window::new(inner);
        let member = match method {
            8 => Member::Deflate(DeflateDecoder::new(window)),
            12 => Member::Bzip2(Bzip2::new(window)),
            14 => {
                // Two bytes of version, two of length and five of settings.
                let header = window.peek(9).ok()?.to_vec();
                if header.len() < 9 || header[2..4] != [5, 0] {
                    return None;
                }
                window.skip(9);
                let dictionary = u32::from_le_bytes([header[5], header[6], header[7], header[8]]);
                let needed =
                    lzma_rust2::lzma_get_memory_usage_by_props(dictionary, header[4]).ok()?;
                if needed > XZ_MEMORY {
                    return None;
                }
                Member::Lzma(Box::new(
                    LzmaReader::new_with_props(window, size, header[4], dictionary, None).ok()?,
                ))
            }
            93 | 95 => Member::None(Some(window)),
            _ => return None,
        };
        Some(Self {
            member,
            can_go_on: matches!(method, 93 | 95),
        })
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
        let start = window.peek(10)?;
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
        self.member = match Format::of(start) {
            Format::Gzip => Member::Gzip(Box::new(GzDecoder::new(window))),
            Format::Bzip2 => Member::Bzip2(Bzip2::new(window)),
            Format::Xz => Member::Xz(Box::new(XzReader::new_mem_limit(window, true, XZ_MEMORY))),
            Format::Zstd => Member::Zstd(Box::new(
                StreamingDecoder::new(window).map_err(|error| too_large(&error))?,
            )),
            _ => return Err(damaged("something else behind the end")),
        };
        Ok(true)
    }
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
