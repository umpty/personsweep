//! Unpacks bzip2.

use std::io::{self, Read};

use crate::window::Window;

const BLOCK_MARK: u64 = 0x3141_5926_5359;
const END_MARK: u64 = 0x1772_4538_5090;
/// How many symbols are read with the same table.
const GROUP: usize = 50;
const LONGEST_CODE: usize = 20;

fn damaged(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Gives the content of one stream, and leaves what is behind it.
pub(super) struct Bzip2<R> {
    bits: Bits<R>,
    /// The largest block, or nothing before the header is read.
    largest: Option<usize>,
    block: Block,
    sum: u32,
    is_done: bool,
}

impl<R: Read> Bzip2<R> {
    pub(super) fn new(window: Window<R>) -> Self {
        Self {
            bits: Bits {
                window,
                held: 0,
                count: 0,
            },
            largest: None,
            block: Block::default(),
            sum: 0,
            is_done: false,
        }
    }

    pub(super) fn into_inner(self) -> Window<R> {
        self.bits.window
    }

    /// Reads the next block, or the end.
    fn next(&mut self) -> io::Result<()> {
        let largest = if let Some(largest) = self.largest {
            largest
        } else {
            let header = self.bits.take(32)?;
            let level = header & 0xff;
            if header >> 8 != 0x0042_5a68 || !(0x31..=0x39).contains(&level) {
                return Err(damaged("not bzip2"));
            }
            let largest = usize::try_from(level - 0x30).unwrap_or(9) * 100_000;
            *self.largest.insert(largest)
        };
        match self.bits.take(24)? << 24 | self.bits.take(24)? {
            BLOCK_MARK => {
                self.block.read(&mut self.bits, largest)?;
                self.sum = self.sum.rotate_left(1) ^ self.block.expected;
                Ok(())
            }
            END_MARK if self.bits.take(32)? == u64::from(self.sum) => {
                self.is_done = true;
                Ok(())
            }
            END_MARK => Err(damaged("a wrong sum")),
            _ => Err(damaged("no block")),
        }
    }
}

impl<R: Read> Read for Bzip2<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while !self.is_done && !into.is_empty() {
            let count = self.block.write(into)?;
            if count > 0 {
                return Ok(count);
            }
            self.next()?;
        }
        Ok(0)
    }
}

/// Reads bits, the highest of each byte first, and never a byte too much behind
/// the end of the stream.
struct Bits<R> {
    window: Window<R>,
    held: u64,
    count: u32,
}

impl<R: Read> Bits<R> {
    /// Looks at up to 32 bits, with zeros behind the end of the file.
    fn peek(&mut self, count: u32) -> io::Result<u64> {
        while self.count < count {
            let Some(byte) = self.window.next()? else {
                return Ok((self.held << (count - self.count)) & ((1 << count) - 1));
            };
            self.window.skip(1);
            self.held = self.held << 8 | u64::from(byte);
            self.count += 8;
        }
        Ok((self.held >> (self.count - count)) & ((1 << count) - 1))
    }

    fn drop(&mut self, count: u32) -> io::Result<()> {
        self.count = self
            .count
            .checked_sub(count)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        Ok(())
    }

    fn take(&mut self, count: u32) -> io::Result<u64> {
        let bits = self.peek(count)?;
        self.drop(count)?;
        Ok(bits)
    }

    fn number(&mut self, count: u32) -> io::Result<usize> {
        Ok(usize::try_from(self.take(count)?).unwrap_or(usize::MAX))
    }

    fn flag(&mut self) -> io::Result<bool> {
        Ok(self.take(1)? == 1)
    }
}

/// The codes of one table, which get longer with their number.
struct Codes {
    /// Behind the last code of each length, moved to the longest length.
    limits: [u32; LONGEST_CODE + 2],
    /// What to take from a code to get its place among the symbols.
    offsets: [u32; LONGEST_CODE + 2],
    symbols: Vec<u16>,
}

impl Codes {
    fn new(lengths: &[u8]) -> Self {
        let mut codes = Self {
            limits: [0; LONGEST_CODE + 2],
            offsets: [0; LONGEST_CODE + 2],
            symbols: Vec::with_capacity(lengths.len()),
        };
        let mut code = 0_u32;
        for length in 1..=LONGEST_CODE {
            let before = u32::try_from(codes.symbols.len()).unwrap_or(0);
            for (symbol, _) in (0_u16..)
                .zip(lengths)
                .filter(|(_, own)| usize::from(**own) == length)
            {
                codes.symbols.push(symbol);
            }
            let here = u32::try_from(codes.symbols.len()).unwrap_or(0) - before;
            codes.offsets[length] = code.wrapping_sub(before);
            code += here;
            codes.limits[length] = code << (LONGEST_CODE - length);
            code <<= 1;
        }
        codes
    }

    fn next<R: Read>(&self, bits: &mut Bits<R>) -> io::Result<u16> {
        let ahead = u32::try_from(bits.peek(20)?).unwrap_or(0);
        for length in 1..=LONGEST_CODE {
            if ahead < self.limits[length] {
                bits.drop(u32::try_from(length).unwrap_or(0))?;
                let code = ahead >> (LONGEST_CODE - length);
                let place = code.wrapping_sub(self.offsets[length]) as usize;
                return self
                    .symbols
                    .get(place)
                    .copied()
                    .ok_or_else(|| damaged("a wrong code"));
            }
        }
        Err(damaged("a wrong code"))
    }
}

/// One block, and how much of it was given.
#[derive(Default)]
struct Block {
    /// In the low byte a letter, and above it the place of the one that follows.
    chain: Vec<u32>,
    place: u32,
    left: usize,
    /// The last letter and how often it came. Behind four of them a number says
    /// how many more there are.
    last: u8,
    run: u8,
    repeat: u8,
    sum: Sum,
    expected: u32,
}

impl Block {
    fn read<R: Read>(&mut self, bits: &mut Bits<R>, largest: usize) -> io::Result<()> {
        let expected = u32::try_from(bits.take(32)?).unwrap_or(0);
        if bits.flag()? {
            return Err(damaged("a block of a very old version"));
        }
        let first = bits.number(24)?;
        let letters = letters(bits)?;
        let mut chain = std::mem::take(&mut self.chain);
        chain.clear();
        contents(bits, letters, largest, &mut chain)?;
        if first >= chain.len() {
            return Err(damaged("a wrong start"));
        }
        // The letters in order say where each one goes on.
        let mut places = [0_u32; 256];
        for letter in &chain {
            places[*letter as usize] += 1;
        }
        let mut sum = 0;
        for place in &mut places {
            sum += std::mem::replace(place, sum);
        }
        for at in 0..chain.len() {
            let letter = (chain[at] & 0xff) as usize;
            let place = places[letter] as usize;
            places[letter] += 1;
            chain[place] |= u32::try_from(at).unwrap_or(0) << 8;
        }
        *self = Self {
            place: chain[first] >> 8,
            left: chain.len(),
            chain,
            expected,
            ..Self::default()
        };
        Ok(())
    }

    fn write(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let mut count = 0;
        while count < into.len() {
            if self.repeat > 0 {
                self.repeat -= 1;
            } else if self.left > 0 {
                let link = self.chain[self.place as usize];
                self.place = link >> 8;
                self.left -= 1;
                let letter = link.to_le_bytes()[0];
                if self.run == 4 {
                    self.run = 0;
                    self.repeat = letter;
                    continue;
                }
                self.run = if letter == self.last { self.run + 1 } else { 1 };
                self.last = letter;
            } else {
                break;
            }
            into[count] = self.last;
            count += 1;
        }
        self.sum.add(&into[..count]);
        if count == 0 && !self.chain.is_empty() && self.sum.value() != self.expected {
            return Err(damaged("a wrong sum"));
        }
        Ok(count)
    }
}

/// The letters that the block has.
fn letters<R: Read>(bits: &mut Bits<R>) -> io::Result<Vec<u8>> {
    let used = bits.take(16)?;
    let mut letters = Vec::new();
    for high in 0..16_u8 {
        if used >> (15 - high) & 1 == 1 {
            let part = bits.take(16)?;
            letters.extend(
                (0..16_u8)
                    .filter(|low| part >> (15 - low) & 1 == 1)
                    .map(|low| high << 4 | low),
            );
        }
    }
    if letters.is_empty() {
        return Err(damaged("a block without letters"));
    }
    Ok(letters)
}

/// The tables, and which one is for each group of symbols.
fn tables<R: Read>(bits: &mut Bits<R>, symbols: usize) -> io::Result<(Vec<Codes>, Vec<u8>)> {
    let count = bits.number(3)?;
    let groups = bits.number(15)?;
    if !(2..=6).contains(&count) || groups == 0 {
        return Err(damaged("no tables"));
    }
    let mut order: Vec<u8> = (0..6).collect();
    let mut chosen = Vec::with_capacity(groups);
    for _ in 0..groups {
        let mut place = 0;
        while bits.flag()? {
            place += 1;
            if place >= count {
                return Err(damaged("a wrong table"));
            }
        }
        let table = order.remove(place);
        order.insert(0, table);
        chosen.push(table);
    }
    let mut tables = Vec::with_capacity(count);
    for _ in 0..count {
        let mut length = bits.number(5)?;
        let mut lengths = Vec::with_capacity(symbols);
        for _ in 0..symbols {
            while bits.flag()? {
                length = if bits.flag()? {
                    length.wrapping_sub(1)
                } else {
                    length + 1
                };
                if !(1..=LONGEST_CODE).contains(&length) {
                    return Err(damaged("a wrong length"));
                }
            }
            if !(1..=LONGEST_CODE).contains(&length) {
                return Err(damaged("a wrong length"));
            }
            lengths.push(u8::try_from(length).unwrap_or(0));
        }
        tables.push(Codes::new(&lengths));
    }
    Ok((tables, chosen))
}

/// The letters of the block in the order that they were sorted to.
fn contents<R: Read>(
    bits: &mut Bits<R>,
    mut letters: Vec<u8>,
    largest: usize,
    chain: &mut Vec<u32>,
) -> io::Result<()> {
    let end = letters.len() + 1;
    let (tables, chosen) = tables(bits, end + 1)?;
    let (mut run, mut weight) = (0_usize, 1_usize);
    for table in chosen {
        let table = &tables[usize::from(table)];
        for _ in 0..GROUP {
            let symbol = usize::from(table.next(bits)?);
            if symbol < 2 {
                // Two symbols write the length of a run of the same letter.
                run += weight << symbol;
                weight <<= 1;
                if run > largest {
                    return Err(damaged("a block that is too long"));
                }
                continue;
            }
            chain.resize(chain.len() + run, u32::from(letters[0]));
            (run, weight) = (0, 1);
            if chain.len() + usize::from(symbol != end) > largest {
                return Err(damaged("a block that is too long"));
            }
            if symbol == end {
                return Ok(());
            }
            let letter = letters.remove(symbol - 1);
            letters.insert(0, letter);
            chain.push(u32::from(letter));
        }
    }
    Err(damaged("a block without an end"))
}

/// The sum that bzip2 uses: that of gzip with the bits the other way around.
struct Sum(u32);

const SUMS: [u32; 256] = {
    let mut sums = [0; 256];
    let mut at = 0_u32;
    while at < 256 {
        let mut sum = at << 24;
        let mut bit = 0;
        while bit < 8 {
            sum = if sum >> 31 == 1 {
                sum << 1 ^ 0x04c1_1db7
            } else {
                sum << 1
            };
            bit += 1;
        }
        sums[at as usize] = sum;
        at += 1;
    }
    sums
};

impl Default for Sum {
    fn default() -> Self {
        Self(u32::MAX)
    }
}

impl Sum {
    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            let [high, ..] = self.0.to_be_bytes();
            self.0 = self.0 << 8 ^ SUMS[usize::from(high ^ byte)];
        }
    }

    fn value(&self) -> u32 {
        !self.0
    }
}
