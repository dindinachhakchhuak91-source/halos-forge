//! Writes WAV files, also while they are still being recorded.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use crate::filters::noise;

/// How each sample is written.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bits {
    I16,
    I24,
    F32,
}

impl Bits {
    /// 16, 24 or 32.
    pub fn of(n: u32) -> Bits {
        match n {
            16 => Bits::I16,
            32 => Bits::F32,
            _ => Bits::I24,
        }
    }

    fn bytes(self) -> u32 {
        match self {
            Bits::I16 => 2,
            Bits::I24 => 3,
            Bits::F32 => 4,
        }
    }
}

pub struct Wav {
    out: BufWriter<File>,
    bits: Bits,
    channels: u16,
    /// Samples of one channel written.
    pub frames: u64,
    since: u64,
}

impl Wav {
    pub fn create(path: &Path, rate: u32, channels: u16, bits: Bits) -> std::io::Result<Wav> {
        let mut w = Wav { out: BufWriter::with_capacity(1 << 16, File::create(path)?), bits, channels, frames: 0, since: 0 };
        let b = bits.bytes();
        let o = &mut w.out;
        o.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
        o.write_all(&16u32.to_le_bytes())?;
        o.write_all(&(if bits == Bits::F32 { 3u16 } else { 1 }).to_le_bytes())?;
        o.write_all(&channels.to_le_bytes())?;
        o.write_all(&rate.to_le_bytes())?;
        o.write_all(&(rate * channels as u32 * b).to_le_bytes())?;
        o.write_all(&((channels as u32 * b) as u16).to_le_bytes())?;
        o.write_all(&((b * 8) as u16).to_le_bytes())?;
        o.write_all(b"data\0\0\0\0")?;
        Ok(w)
    }

    /// Adds samples, the channels in turn.
    pub fn write(&mut self, x: &[f32]) -> std::io::Result<()> {
        for (i, v) in x.iter().enumerate() {
            match self.bits {
                Bits::F32 => self.out.write_all(&v.to_le_bytes())?,
                Bits::I24 => self.out.write_all(&((v.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32).to_le_bytes()[..3])?,
                Bits::I16 => {
                    // A breath of noise hides the steps (TPDF dither).
                    let k = (self.frames * self.channels as u64 + i as u64) * 2;
                    let d = (noise(k) + noise(k + 1)) * 0.5;
                    self.out.write_all(&((v * 32767.0 + d).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes())?;
                }
            }
        }
        let n = x.len() as u64 / self.channels as u64;
        self.frames += n;
        self.since += n;
        // Every so often the file is made whole, so a crash loses nothing.
        if self.since > 480_000 {
            self.whole()?;
        }
        Ok(())
    }

    fn whole(&mut self) -> std::io::Result<()> {
        self.since = 0;
        let data = (self.frames * self.channels as u64 * self.bits.bytes() as u64).min(u32::MAX as u64 - 36) as u32;
        let end = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(4))?;
        self.out.write_all(&(data + 36).to_le_bytes())?;
        self.out.seek(SeekFrom::Start(40))?;
        self.out.write_all(&data.to_le_bytes())?;
        self.out.seek(SeekFrom::Start(end))?;
        self.out.flush()
    }

    pub fn finish(mut self) -> std::io::Result<u64> {
        if self.bits == Bits::I24 && (self.frames * self.channels as u64) % 2 == 1 {
            self.out.write_all(&[0])?;
        }
        self.whole()?;
        Ok(self.frames)
    }
}

/// Writes a whole sound at 48 kHz.
pub fn save(path: &Path, x: &[[f32; 2]], bits: Bits) -> Result<(), String> {
    let go = || -> std::io::Result<()> {
        let mut w = Wav::create(path, crate::filters::RATE, 2, bits)?;
        w.write(x.as_flattened())?;
        w.finish().map(|_| ())
    };
    go().map_err(|e| format!("can't write {}: {e}", path.display()))
}
