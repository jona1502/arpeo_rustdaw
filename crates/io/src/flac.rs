//! FLAC Dateien schreiben (ADR 0054, Nachtrag): ein kleiner eigener Encoder, 16 und 24 Bit.
//!
//! Nach RFC 9639, nur der Teil, den wir brauchen: feste Blockgröße [`BLOCK`], je Kanal ein
//! Subframe konstant, unkodiert oder mit festem Vorhersager (Ordnung 0 bis 4) und Rice
//! kodiertem Rest, bei Stereo die kürzeste der vier Kanalaufteilungen. `STREAMINFO` trägt die
//! MD5 Summe der Samples, jeder Rahmen seine Prüfsummen. Geschrieben wird Block für Block, der
//! Kopf wird am Ende nachgetragen.

use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

use crate::AudioBuffer;
use crate::write::{Rng, WriteError, WriteOptions, atomic, quantize};

/// Frames je Rahmen, der letzte darf kürzer sein.
const BLOCK: usize = 4096;
/// Größte Zahl der Teilungen des Rests als Zweierpotenz.
const MAX_PARTITION_ORDER: u32 = 6;
/// Größter Rice Parameter (5 Bit, 31 ist der Ausweg, den wir nicht brauchen).
const MAX_RICE: u32 = 30;
/// Länge von Kennung, Blockkopf und `STREAMINFO`.
const HEADER_LEN: usize = 4 + 4 + 34;

/// Auflösung einer FLAC Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlacDepth {
    /// 16 Bit.
    Bits16,
    /// 24 Bit.
    Bits24,
}

impl FlacDepth {
    fn bits(self) -> u32 {
        match self {
            Self::Bits16 => 16,
            Self::Bits24 => 24,
        }
    }
}

/// Schreibt `buffer` als Stereo FLAC, atomar wie [`crate::write_wav`]. Quantisiert und dithert
/// genau wie das WAV Format gleicher Auflösung, beide Dateien tragen also dieselben Samples.
pub fn write_flac(
    path: impl AsRef<Path>,
    buffer: &AudioBuffer,
    depth: FlacDepth,
    options: &WriteOptions,
) -> Result<(), WriteError> {
    if buffer.left.len() != buffer.right.len() {
        return Err(WriteError::LengthMismatch);
    }
    // 20 Bit im Kopf.
    if buffer.sample_rate == 0 || buffer.sample_rate >= 1 << 20 {
        return Err(WriteError::InvalidRate);
    }
    atomic(path.as_ref(), |tmp| {
        let bits = depth.bits();
        let file = std::fs::File::create(tmp).map_err(WriteError::Io)?;
        let out = io::BufWriter::new(file);
        let mut encoder = Encoder::new(out, 2, bits, buffer.sample_rate).map_err(WriteError::Io)?;
        let mut rng = Rng(options.seed);
        let mut channels = [Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK)];
        for (left, right) in buffer.left.chunks(BLOCK).zip(buffer.right.chunks(BLOCK)) {
            channels.iter_mut().for_each(Vec::clear);
            for (&l, &r) in left.iter().zip(right) {
                for (x, out) in [l, r].into_iter().zip(&mut channels) {
                    out.push(quantize(x, bits, options.dither.then_some(&mut rng)));
                }
            }
            encoder.block(&channels).map_err(WriteError::Io)?;
        }
        encoder.finish().map_err(WriteError::Io)
    })
}

/// Schreibt Kopf und Rahmen in einen Strom.
struct Encoder<W> {
    out: W,
    channels: usize,
    bits: u32,
    rate: u32,
    frames: u64,
    samples: u64,
    /// Kleinster und größter Rahmen in Bytes.
    frame_bytes: Option<(usize, usize)>,
    md5: Md5,
}

impl<W: Write + Seek> Encoder<W> {
    /// `channels` 1 oder 2, `bits` 16 oder 24.
    fn new(mut out: W, channels: usize, bits: u32, rate: u32) -> io::Result<Self> {
        out.write_all(&[0; HEADER_LEN])?;
        Ok(Self {
            out,
            channels,
            bits,
            rate,
            frames: 0,
            samples: 0,
            frame_bytes: None,
            md5: Md5::new(),
        })
    }

    /// Ein Rahmen aus höchstens [`BLOCK`] Frames je Kanal, alle gleich lang. Nur der letzte
    /// darf kürzer sein.
    fn block(&mut self, channels: &[Vec<i32>]) -> io::Result<()> {
        let n = channels.first().map_or(0, Vec::len);
        if n == 0 {
            return Ok(());
        }
        let bytes = self.bits as usize / 8;
        for i in 0..n {
            for c in channels {
                self.md5.update(&c[i].to_le_bytes()[..bytes]);
            }
        }
        let frame = encode_frame(channels, self.bits, self.rate, self.frames);
        self.out.write_all(&frame)?;
        let (least, most) = self.frame_bytes.unwrap_or((frame.len(), frame.len()));
        self.frame_bytes = Some((least.min(frame.len()), most.max(frame.len())));
        self.frames += 1;
        self.samples += n as u64;
        Ok(())
    }

    /// Trägt den Kopf nach.
    fn finish(mut self) -> io::Result<()> {
        let (least, most) = self.frame_bytes.unwrap_or((0, 0));
        let mut w = BitWriter::default();
        w.bytes.extend_from_slice(b"fLaC");
        // Letzter Block, Art STREAMINFO, 34 Bytes.
        w.put(0x80, 8);
        w.put(34, 24);
        w.put(BLOCK as u64, 16);
        w.put(BLOCK as u64, 16);
        w.put(least as u64, 24);
        w.put(most as u64, 24);
        w.put(u64::from(self.rate), 20);
        w.put(self.channels as u64 - 1, 3);
        w.put(u64::from(self.bits) - 1, 5);
        w.put(self.samples, 36);
        w.bytes.extend_from_slice(&self.md5.finish());
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&w.bytes)?;
        self.out.flush()
    }
}

/// Bits von oben nach unten in Bytes.
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    acc: u64,
    pending: u32,
}

impl BitWriter {
    /// Die unteren `n` Bits von `value`, `n` höchstens 56.
    fn put(&mut self, value: u64, n: u32) {
        self.acc = (self.acc << n) | (value & ((1u64 << n) - 1));
        self.pending += n;
        while self.pending >= 8 {
            self.pending -= 8;
            self.bytes.push((self.acc >> self.pending) as u8);
        }
    }

    /// `value` als Zweierkomplement mit `n` Bit.
    fn put_signed(&mut self, value: i32, n: u32) {
        self.put(value as u64, n);
    }

    /// Rice Code: Quotient als Nullen mit einer Eins, dann `k` Bit Rest.
    fn put_rice(&mut self, value: u32, k: u32) {
        let mut zeros = value >> k;
        while zeros >= 32 {
            self.put(0, 32);
            zeros -= 32;
        }
        self.put(1, zeros + 1);
        self.put(u64::from(value), k);
    }

    /// Füllt das letzte Byte mit Nullen.
    fn align(&mut self) {
        if self.pending > 0 {
            self.put(0, 8 - self.pending);
        }
    }
}

/// Wie ein Kanal eines Rahmens kodiert wird, mit seiner Länge in Bits.
struct Subframe {
    bits: u32,
    samples: Vec<i32>,
    kind: Kind,
    cost: u64,
}

enum Kind {
    Constant,
    Verbatim,
    Fixed {
        order: usize,
        residual: Vec<u32>,
        /// Rice Parameter je Teil.
        params: Vec<u32>,
    },
}

/// Die kürzeste Kodierung für `samples` mit `bits` Bit je Wert.
fn plan(samples: Vec<i32>, bits: u32) -> Subframe {
    let n = samples.len();
    let header = 8u64;
    if samples.iter().all(|&s| s == samples[0]) {
        return Subframe {
            bits,
            cost: header + u64::from(bits),
            kind: Kind::Constant,
            samples,
        };
    }
    let verbatim = header + n as u64 * u64::from(bits);
    // Die Ordnung mit der kleinsten Summe der Beträge des Rests.
    let mut diff: Vec<i64> = samples.iter().map(|&s| i64::from(s)).collect();
    let mut best: (u64, usize, Vec<i64>) = (u64::MAX, 0, Vec::new());
    for order in 0..=4.min(n - 1) {
        if order > 0 {
            for i in (order..n).rev() {
                diff[i] -= diff[i - 1];
            }
        }
        let sum = diff[order..].iter().map(|d| d.unsigned_abs()).sum();
        if sum < best.0 {
            best = (sum, order, diff[order..].to_vec());
        }
    }
    let (_, order, residual) = best;
    // Zickzack: 0, -1, 1, -2 wird 0, 1, 2, 3. Der Rest passt bei 25 Bit sicher in 32.
    let residual: Vec<u32> = residual
        .iter()
        .map(|&r| ((r << 1) ^ (r >> 63)) as u32)
        .collect();
    let (params, rice_cost) = partition(&residual, n, order);
    let fixed = header + order as u64 * u64::from(bits) + rice_cost;
    let (kind, cost) = if fixed < verbatim {
        let kind = Kind::Fixed {
            order,
            residual,
            params,
        };
        (kind, fixed)
    } else {
        (Kind::Verbatim, verbatim)
    };
    Subframe {
        bits,
        samples,
        kind,
        cost,
    }
}

/// Bester Rice Parameter eines Teils und die Länge seiner Codes.
fn rice_param(part: &[u32]) -> (u32, u64) {
    let sum: u64 = part.iter().map(|&u| u64::from(u)).sum();
    let mean = sum / part.len().max(1) as u64;
    let guess = mean.checked_ilog2().unwrap_or(0);
    (guess.saturating_sub(1)..=(guess + 1).min(MAX_RICE))
        .map(|k| {
            let quotients: u64 = part.iter().map(|&u| u64::from(u >> k)).sum();
            (k, quotients + part.len() as u64 * u64::from(k + 1))
        })
        .min_by_key(|&(_, cost)| cost)
        .unwrap_or((0, u64::MAX))
}

/// Die Teile des Rests: alle gleich lang (Blocklänge durch eine Zweierpotenz), der erste um die
/// Ordnung kürzer.
fn parts(residual: &[u32], n: usize, order: usize, partitions: usize) -> Vec<&[u32]> {
    let size = n / partitions;
    let mut rest = residual;
    (0..partitions)
        .map(|i| {
            let len = if i == 0 { size - order } else { size };
            let (part, tail) = rest.split_at(len);
            rest = tail;
            part
        })
        .collect()
}

/// Parameter der besten Teilung und die Bits des ganzen Rests samt Angaben.
fn partition(residual: &[u32], n: usize, order: usize) -> (Vec<u32>, u64) {
    (0..=MAX_PARTITION_ORDER)
        .map(|p| 1usize << p)
        .filter(|&count| count == 1 || (n.is_multiple_of(count) && n / count > order))
        .map(|count| {
            let chosen: Vec<(u32, u64)> = parts(residual, n, order, count)
                .into_iter()
                .map(rice_param)
                .collect();
            let params: Vec<u32> = chosen.iter().map(|c| c.0).collect();
            let width = u64::from(param_bits(&params));
            let cost = 2 + 4 + chosen.iter().map(|c| width + c.1).sum::<u64>();
            (params, cost)
        })
        .min_by_key(|&(_, cost)| cost)
        .unwrap_or((Vec::new(), u64::MAX))
}

/// 4 Bit je Parameter, ab 15 braucht es die Art mit 5 Bit.
fn param_bits(params: &[u32]) -> u32 {
    if params.iter().any(|&k| k > 14) { 5 } else { 4 }
}

fn write_subframe(w: &mut BitWriter, s: &Subframe) {
    let bits = s.bits;
    match &s.kind {
        Kind::Constant => {
            w.put(0b0000_0000, 8);
            w.put_signed(s.samples[0], bits);
        }
        Kind::Verbatim => {
            w.put(0b0000_0010, 8);
            s.samples.iter().for_each(|&x| w.put_signed(x, bits));
        }
        Kind::Fixed {
            order,
            residual,
            params,
        } => {
            w.put(0b0001_0000 | (*order as u64) << 1, 8);
            s.samples[..*order]
                .iter()
                .for_each(|&x| w.put_signed(x, bits));
            let width = param_bits(params);
            w.put(u64::from(width - 4), 2);
            w.put(u64::from(params.len().ilog2()), 4);
            let split = parts(residual, s.samples.len(), *order, params.len());
            for (part, &k) in split.into_iter().zip(params) {
                w.put(u64::from(k), width);
                part.iter().for_each(|&u| w.put_rice(u, k));
            }
        }
    }
}

/// Die Subframes eines Rahmens und der Code der Kanalaufteilung.
fn subframes(channels: &[Vec<i32>], bits: u32) -> (u64, Vec<Subframe>) {
    let [left, right] = channels else {
        let mono = channels.iter().map(|c| plan(c.clone(), bits)).collect();
        return (channels.len() as u64 - 1, mono);
    };
    let pairs = || left.iter().zip(right);
    let mid = pairs().map(|(&l, &r)| (l + r) >> 1).collect();
    let side = pairs().map(|(&l, &r)| l - r).collect();
    let l = plan(left.clone(), bits);
    let r = plan(right.clone(), bits);
    let m = plan(mid, bits);
    // Die Differenz braucht ein Bit mehr.
    let s = plan(side, bits + 1);
    let costs = [
        (0b0001, l.cost + r.cost),
        (0b1000, l.cost + s.cost),
        (0b1001, s.cost + r.cost),
        (0b1010, m.cost + s.cost),
    ];
    let (code, _) = costs
        .into_iter()
        .min_by_key(|&(_, cost)| cost)
        .unwrap_or(costs[0]);
    let chosen = match code {
        0b1000 => vec![l, s],
        0b1001 => vec![s, r],
        0b1010 => vec![m, s],
        _ => vec![l, r],
    };
    (code, chosen)
}

/// Die Nummer des Rahmens wie UTF-8 kodiert, bis 36 Bit.
fn put_number(w: &mut BitWriter, value: u64) {
    if value < 0x80 {
        w.put(value, 8);
        return;
    }
    // Folgebytes zu je 6 Bit, das erste trägt so viele Einsen, wie es Bytes sind.
    let more = (1..=6u32)
        .find(|&m| value < 1 << (6 * m + 6 - m))
        .unwrap_or(6);
    let lead = (0xFF00u64 >> (more + 1)) & 0xFF;
    w.put(lead | value >> (6 * more), 8);
    for i in (0..more).rev() {
        w.put(0x80 | (value >> (6 * i)) & 0x3F, 8);
    }
}

fn encode_frame(channels: &[Vec<i32>], bits: u32, rate: u32, number: u64) -> Vec<u8> {
    let n = channels.first().map_or(0, Vec::len);
    let (assignment, subframes) = subframes(channels, bits);
    let rate_code = match rate {
        88_200 => 1,
        176_400 => 2,
        192_000 => 3,
        8_000 => 4,
        16_000 => 5,
        22_050 => 6,
        24_000 => 7,
        32_000 => 8,
        44_100 => 9,
        48_000 => 10,
        96_000 => 11,
        // Steht in STREAMINFO.
        _ => 0,
    };
    let mut w = BitWriter::default();
    // Sync, reserviert, feste Blockgröße.
    w.put(0xFFF8, 16);
    w.put(if n == BLOCK { 0b1100 } else { 0b0111 }, 4);
    w.put(rate_code, 4);
    w.put(assignment, 4);
    w.put(if bits == 16 { 0b100 } else { 0b110 }, 3);
    w.put(0, 1);
    put_number(&mut w, number);
    if n != BLOCK {
        w.put(n as u64 - 1, 16);
    }
    let crc = crc8(&w.bytes);
    w.put(u64::from(crc), 8);
    subframes.iter().for_each(|s| write_subframe(&mut w, s));
    w.align();
    let crc = crc16(&w.bytes);
    w.put(u64::from(crc), 16);
    w.bytes
}

/// CRC-8 mit Polynom 0x07, Start 0.
fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0, |crc, &b| {
        (0..8).fold(crc ^ b, |c, _| {
            (c << 1) ^ if c & 0x80 != 0 { 0x07 } else { 0 }
        })
    })
}

/// CRC-16 mit Polynom 0x8005, Start 0.
fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0, |crc, &b| {
        (0..8).fold(crc ^ (u16::from(b) << 8), |c, _| {
            (c << 1) ^ if c & 0x8000 != 0 { 0x8005 } else { 0 }
        })
    })
}

/// MD5 nach RFC 1321, hier nur als Prüfsumme der Samples.
struct Md5 {
    state: [u32; 4],
    block: [u8; 64],
    len: u64,
    table: [u32; 64],
}

impl Md5 {
    fn new() -> Self {
        Self {
            state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476],
            block: [0; 64],
            len: 0,
            // So definiert es die RFC.
            table: std::array::from_fn(|i| (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32),
        }
    }

    fn update(&mut self, data: &[u8]) {
        for &byte in data {
            self.block[(self.len % 64) as usize] = byte;
            self.len += 1;
            if self.len.is_multiple_of(64) {
                self.compress();
            }
        }
    }

    fn compress(&mut self) {
        const SHIFT: [[u32; 4]; 4] = [
            [7, 12, 17, 22],
            [5, 9, 14, 20],
            [4, 11, 16, 23],
            [6, 10, 15, 21],
        ];
        let mut words = [0u32; 16];
        for (w, b) in words.iter_mut().zip(self.block.as_chunks::<4>().0) {
            *w = u32::from_le_bytes(*b);
        }
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a
                .wrapping_add(f)
                .wrapping_add(self.table[i])
                .wrapping_add(words[g]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(SHIFT[i / 16][i % 4]));
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }

    fn finish(mut self) -> [u8; 16] {
        let bits = self.len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.len % 64 != 56 {
            self.update(&[0]);
        }
        self.update(&bits.to_le_bytes());
        let mut out = [0; 16];
        for (o, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *o = s.to_le_bytes();
        }
        out
    }
}

#[cfg(test)]
#[path = "flac_tests.rs"]
mod tests;
