//! Layered Photoshop files (.psd) of a drawing, for other drawing apps.

use crate::compose::LayerBlend;
use crate::paint::Raster;

/// A layer to write, bottom first in the list.
pub struct PsdLayer<'a> {
    pub name: String,
    pub raster: &'a Raster,
    /// 0..1.
    pub opacity: f32,
    pub visible: bool,
    pub clip: bool,
    pub blend: LayerBlend,
    /// How much each pixel is hidden (the mask's alpha).
    pub mask: Option<&'a Raster>,
}

/// Packs a row the way PSD does (PackBits).
fn pack(row: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < row.len() {
        let run = row[i..].iter().take(128).take_while(|b| **b == row[i]).count();
        if run >= 2 {
            out.push((257 - run) as u8);
            out.push(row[i]);
            i += run;
            continue;
        }
        let start = i;
        while i < row.len() && i - start < 128 && !(i + 1 < row.len() && row[i] == row[i + 1]) {
            i += 1;
        }
        out.push((i - start - 1) as u8);
        out.extend_from_slice(&row[start..i]);
    }
}

fn u16b(o: &mut Vec<u8>, v: usize) {
    o.extend_from_slice(&(v as u16).to_be_bytes());
}

fn u32b(o: &mut Vec<u8>, v: usize) {
    o.extend_from_slice(&(v as u32).to_be_bytes());
}

/// The file: `flat` is the whole picture (straight RGBA8, `w`×`h`) that apps without
/// layers show.
pub fn write(w: u32, h: u32, layers: &[PsdLayer], flat: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend_from_slice(b"8BPS");
    u16b(&mut o, 1);
    o.extend_from_slice(&[0; 6]);
    u16b(&mut o, 3);
    u32b(&mut o, h as usize);
    u32b(&mut o, w as usize);
    u16b(&mut o, 8); // bits
    u16b(&mut o, 3); // RGB
    u32b(&mut o, 0);
    u32b(&mut o, 0);

    let mut records = Vec::new();
    let mut pixels = Vec::new();
    u16b(&mut records, layers.len());
    for l in layers {
        // The part of the layer on the canvas.
        let b = l.raster.bounds().unwrap_or([0.0; 4]);
        let x0 = (b[0] as i32).clamp(0, w as i32);
        let y0 = (b[1] as i32).clamp(0, h as i32);
        let x1 = (b[2] as i32).clamp(x0, w as i32);
        let y1 = (b[3] as i32).clamp(y0, h as i32);
        let (lw, lh) = ((x1 - x0) as usize, (y1 - y0) as usize);
        for v in [y0, x0, y1, x1] {
            u32b(&mut records, v as usize);
        }
        u16b(&mut records, if l.mask.is_some() { 5 } else { 4 });
        let mut chans: [Vec<u8>; 4] = std::array::from_fn(|_| Vec::with_capacity(lw * lh));
        for y in y0..y1 {
            for x in x0..x1 {
                let p = l.raster.pixel(x, y);
                let a = p[3] as f32 / 255.0;
                chans[0].push(p[3]);
                for k in 0..3 {
                    chans[k + 1].push(if p[3] == 0 { 0 } else { (p[k] as f32 / a).round().min(255.0) as u8 });
                }
            }
        }
        // A mask covers the whole canvas: white shows, black hides.
        let mask: Option<Vec<u8>> = l.mask.map(|m| (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))).map(|(x, y)| 255 - m.pixel(x, y)[3]).collect());
        let all = [0xffffu16, 0, 1, 2].into_iter().zip(chans.iter().map(|c| (c, lw, lh))).chain(mask.iter().map(|m| (0xfffeu16, (m, w as usize, h as usize))));
        for (id, (c, lw, lh)) in all {
            let mut data = Vec::new();
            u16b(&mut data, 1);
            let (mut sizes, mut rows) = (Vec::new(), Vec::new());
            for row in c.chunks_exact(lw.max(1)).take(if lw == 0 { 0 } else { lh }) {
                let at = rows.len();
                pack(row, &mut rows);
                u16b(&mut sizes, rows.len() - at);
            }
            data.extend(sizes);
            data.extend(rows);
            records.extend_from_slice(&id.to_be_bytes());
            u32b(&mut records, data.len());
            pixels.extend(data);
        }
        records.extend_from_slice(b"8BIM");
        records.extend_from_slice(l.blend.psd_key());
        records.push((l.opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
        records.push(u8::from(l.clip));
        records.push(if l.visible { 8 } else { 10 });
        records.push(0);
        let mut extra = Vec::new();
        if mask.is_some() {
            u32b(&mut extra, 20);
            for v in [0, 0, h, w] {
                u32b(&mut extra, v as usize);
            }
            extra.extend_from_slice(&[255, 0, 0, 0]);
        } else {
            u32b(&mut extra, 0);
        }
        u32b(&mut extra, 0); // blending ranges
        let short: Vec<u8> = l.name.bytes().map(|b| if b.is_ascii() { b } else { b'_' }).take(60).collect();
        let named = extra.len();
        extra.push(short.len() as u8);
        extra.extend(&short);
        while (extra.len() - named) % 4 != 0 {
            extra.push(0);
        }
        // The full name.
        let full: Vec<u16> = l.name.encode_utf16().collect();
        extra.extend_from_slice(b"8BIMluni");
        let pad = (4 - (4 + full.len() * 2) % 4) % 4;
        u32b(&mut extra, 4 + full.len() * 2 + pad);
        u32b(&mut extra, full.len());
        for c in full {
            extra.extend_from_slice(&c.to_be_bytes());
        }
        extra.extend(std::iter::repeat_n(0, pad));
        u32b(&mut records, extra.len());
        records.extend(extra);
    }
    let mut info = records;
    info.extend(pixels);
    if info.len() % 2 != 0 {
        info.push(0);
    }
    u32b(&mut o, info.len() + 8);
    u32b(&mut o, info.len());
    o.extend(info);
    u32b(&mut o, 0); // no global mask

    // The picture as one.
    u16b(&mut o, 1);
    let (mut sizes, mut rows) = (Vec::new(), Vec::new());
    for k in 0..3 {
        for y in 0..h as usize {
            let row: Vec<u8> = (0..w as usize).map(|x| flat[(y * w as usize + x) * 4 + k]).collect();
            let at = rows.len();
            pack(&row, &mut rows);
            u16b(&mut sizes, rows.len() - at);
        }
    }
    o.extend(sizes);
    o.extend(rows);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_pack_and_unpack_and_the_file_adds_up() {
        let row: Vec<u8> = [vec![7u8; 300], (0..200).map(|i| i as u8).collect(), vec![1, 1, 2, 3, 3]].concat();
        let mut p = Vec::new();
        pack(&row, &mut p);
        let (mut back, mut i) = (Vec::new(), 0);
        while i < p.len() {
            let n = p[i] as i8;
            if n >= 0 {
                back.extend_from_slice(&p[i + 1..i + 2 + n as usize]);
                i += 2 + n as usize;
            } else {
                back.extend(std::iter::repeat_n(p[i + 1], (1 - n as isize) as usize));
                i += 2;
            }
        }
        assert_eq!(back, row);

        let mut r = Raster::default();
        r.put_pixel(3, 2, [10, 20, 30, 255]);
        let f = write(16, 16, &[PsdLayer { name: "Sky é".into(), raster: &r, opacity: 1.0, visible: true, clip: false, blend: LayerBlend::Multiply, mask: None }], &vec![255; 16 * 16 * 4]);
        assert_eq!(&f[..4], b"8BPS");
        let n = |at: usize| u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) as usize;
        let info = 26 + 8;
        assert_eq!(n(info), n(info + 4) + 8, "layer sizes nest");
        let after = info + 4 + n(info);
        assert_eq!(f[after..after + 2], [0, 1], "then the whole picture");
        assert_eq!(f.len(), after + 2 + 16 * 3 * 2 + 16 * 3 * 2, "each row packs to 2 bytes");
        assert!(f.windows(4).any(|w| w == b"mul "));
    }
}
