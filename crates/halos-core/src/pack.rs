//! The `.hls` project file: the project and every media file it uses, in one file.
//!
//! Layout (all numbers little-endian):
//!
//! ```text
//! "HALOSPK1"                      8-byte header
//! media file bytes, as they are   (videos/pictures are already compressed)
//! project (RON text)
//! index (RON): where each part is
//! index offset u64, index length u64, "HLSINDX1"   24-byte footer
//! ```
//!
//! Media is stored unchanged so it can be read in place (FFmpeg reads a byte range of
//! the file); opening a project never unpacks anything.
//!
//! Saving again *appends*: media already in the file stays where it is, new media and a
//! new project + index go at the end, and the last footer wins. Re-saving a big project
//! therefore only writes what changed. Space left by removed media is given back by
//! [`write_fresh`] (Save As).
//!
//! If a save is interrupted, the file still ends with a stale partial write; [`read_index`]
//! then finds the last complete footer before it, i.e. the previous save.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use std::sync::Arc;

use crate::model::{Id, Project};
use crate::paint::{Tile, TileKey, decode_tile, encode_tile};

const HEAD: &[u8; 8] = b"HALOSPK1";
const TAIL: &[u8; 8] = b"HLSINDX1";
const FOOTER: u64 = 24;
/// How far back from the end to look for a complete footer after an interrupted save.
const RECOVER_SCAN: u64 = 64 << 20;

/// A byte range of the pack file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub offset: u64,
    pub len: u64,
}

/// One media file inside the pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackEntry {
    pub id: Id,
    /// File name it had (keeps its extension).
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackIndex {
    pub version: u32,
    pub project: Span,
    pub media: Vec<PackEntry>,
    /// Drawing tiles (compressed), each distinct one once, by content key.
    #[serde(default)]
    pub tiles: Vec<TileEntry>,
}

/// One drawing tile inside the pack.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TileEntry {
    pub key: TileKey,
    pub span: Span,
}

/// Every drawing tile of the project, once each, by content key.
fn project_tiles(p: &Project) -> std::collections::BTreeMap<TileKey, Arc<Tile>> {
    let mut m = std::collections::BTreeMap::new();
    for s in &p.sequences {
        for f in &s.drawing.frames {
            for c in &f.cels {
                for (_, t) in c.raster.tiles() {
                    m.entry(t.key()).or_insert_with(|| t.clone());
                }
            }
        }
    }
    m
}

/// Loads the drawing tiles the project refers to from the pack. Returns how many were
/// missing.
fn load_tiles(f: &mut File, ix: &PackIndex, p: &mut Project) -> usize {
    let spans: std::collections::HashMap<TileKey, Span> = ix.tiles.iter().map(|e| (e.key, e.span)).collect();
    let mut loaded: std::collections::HashMap<TileKey, Option<Arc<Tile>>> = std::collections::HashMap::new();
    let mut missing = 0;
    for s in &mut p.sequences {
        for fr in &mut s.drawing.frames {
            for c in &mut fr.cels {
                missing += c.raster.resolve(&mut |key| {
                    loaded
                        .entry(key)
                        .or_insert_with(|| spans.get(&key).and_then(|sp| read_span(f, *sp).ok()).and_then(|b| decode_tile(&b)).map(Arc::new))
                        .clone()
                });
            }
        }
    }
    missing
}

impl PackIndex {
    pub fn entry(&self, id: Id) -> Option<&PackEntry> {
        self.media.iter().find(|e| e.id == id)
    }

    /// Bytes in the file not used by the current project (old saves, removed media).
    pub fn dead_bytes(&self, file_len: u64) -> u64 {
        let live: u64 = HEAD.len() as u64 + self.project.len + self.media.iter().map(|e| e.span.len).sum::<u64>() + self.tiles.iter().map(|e| e.span.len).sum::<u64>();
        file_len.saturating_sub(live)
    }
}

/// Where a media file's bytes come from when saving.
#[derive(Debug, Clone)]
pub enum Source {
    /// A file on disk.
    File(PathBuf),
    /// A byte range of another file (e.g. media inside another `.hls`).
    Range(PathBuf, Span),
    /// Already in the file being saved to, at this place (append saves only).
    InPlace(Span),
}

/// One media file to save.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: Id,
    pub name: String,
    pub source: Source,
}

pub fn is_pack(path: &Path) -> bool {
    let mut head = [0u8; 8];
    File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == HEAD
}

fn parse_footer(buf: &[u8]) -> Option<(u64, u64)> {
    if buf.len() != FOOTER as usize || &buf[16..24] != TAIL {
        return None;
    }
    Some((u64::from_le_bytes(buf[0..8].try_into().ok()?), u64::from_le_bytes(buf[8..16].try_into().ok()?)))
}

fn read_span(f: &mut File, s: Span) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; usize::try_from(s.len).map_err(|_| io::Error::other("part too large"))?];
    f.seek(SeekFrom::Start(s.offset))?;
    f.read_exact(&mut buf)?;
    Ok(buf)
}

fn try_index(f: &mut File, footer_end: u64) -> Option<PackIndex> {
    if footer_end < FOOTER + HEAD.len() as u64 {
        return None;
    }
    let mut buf = [0u8; FOOTER as usize];
    f.seek(SeekFrom::Start(footer_end - FOOTER)).ok()?;
    f.read_exact(&mut buf).ok()?;
    let (offset, len) = parse_footer(&buf)?;
    if offset + len > footer_end - FOOTER || len > 256 << 20 {
        return None;
    }
    let text = read_span(f, Span { offset, len }).ok()?;
    ron::from_str(std::str::from_utf8(&text).ok()?).ok()
}

/// The index of the pack, and the end of the footer it came from (where the next save
/// appends).
pub fn read_index(path: &Path) -> io::Result<(PackIndex, u64)> {
    let mut f = File::open(path)?;
    let mut head = [0u8; 8];
    f.read_exact(&mut head)?;
    if &head != HEAD {
        return Err(io::Error::other("not a Halos project file"));
    }
    let len = f.metadata()?.len();
    if let Some(ix) = try_index(&mut f, len) {
        return Ok((ix, len));
    }
    // Interrupted save: look backwards for the last complete footer.
    let from = len.saturating_sub(RECOVER_SCAN).max(HEAD.len() as u64);
    let tail = read_span(&mut f, Span { offset: from, len: len - from })?;
    let mut end = tail.len();
    while let Some(p) = tail[..end].windows(TAIL.len()).rposition(|w| w == TAIL) {
        let footer_end = from + p as u64 + TAIL.len() as u64;
        if let Some(ix) = try_index(&mut f, footer_end) {
            return Ok((ix, footer_end));
        }
        end = p + TAIL.len() - 1;
    }
    Err(io::Error::other("the project file is damaged"))
}

/// Reads the project out of a pack.
pub fn read_project(path: &Path) -> Result<(Project, PackIndex), String> {
    let (ix, _) = read_index(path).map_err(|e| e.to_string())?;
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let text = read_span(&mut f, ix.project).map_err(|e| e.to_string())?;
    let text = String::from_utf8(text).map_err(|e| e.to_string())?;
    let mut p = Project::from_ron(&text).map_err(|e| e.to_string())?;
    let missing = load_tiles(&mut f, &ix, &mut p);
    if missing > 0 {
        return Err(format!("the project file is damaged: {missing} drawing tiles are missing"));
    }
    Ok((p, ix))
}

/// Copies one item's bytes to `out` (at `pos`), reporting `progress(bytes)` as it goes.
fn copy_item(out: &mut impl Write, source: &Source, progress: &mut dyn FnMut(u64)) -> io::Result<u64> {
    let (mut r, len): (Box<dyn Read>, u64) = match source {
        Source::File(p) => {
            let f = File::open(p)?;
            let len = f.metadata()?.len();
            (Box::new(f), len)
        }
        Source::Range(p, s) => {
            let mut f = File::open(p)?;
            f.seek(SeekFrom::Start(s.offset))?;
            (Box::new(f.take(s.len)), s.len)
        }
        Source::InPlace(_) => return Ok(0),
    };
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress(n as u64);
    }
    if done != len {
        return Err(io::Error::other("a media file changed while saving"));
    }
    Ok(done)
}

/// Writes media, project and index starting at `pos`. Returns the new index.
fn write_rest(out: &mut (impl Write + Seek), mut pos: u64, project: &Project, items: &[Item], old: Option<&PackIndex>, progress: &mut dyn FnMut(u64)) -> io::Result<PackIndex> {
    let mut media = Vec::with_capacity(items.len());
    for it in items {
        let span = match it.source {
            Source::InPlace(s) => s,
            _ => {
                let len = copy_item(out, &it.source, progress)?;
                let s = Span { offset: pos, len };
                pos += len;
                s
            }
        };
        media.push(PackEntry { id: it.id, name: it.name.clone(), span });
    }
    // Drawing tiles: ones already in the file stay where they are (append saves).
    let had: std::collections::HashMap<TileKey, Span> = old.map(|o| o.tiles.iter().map(|e| (e.key, e.span)).collect()).unwrap_or_default();
    let mut tiles = Vec::new();
    for (key, t) in project_tiles(project) {
        let span = match had.get(&key) {
            Some(s) => *s,
            None => {
                let bytes = encode_tile(&t);
                out.write_all(&bytes)?;
                let s = Span { offset: pos, len: bytes.len() as u64 };
                pos += s.len;
                s
            }
        };
        tiles.push(TileEntry { key, span });
    }
    let text = project.to_ron().map_err(io::Error::other)?;
    out.write_all(text.as_bytes())?;
    let project_span = Span { offset: pos, len: text.len() as u64 };
    pos += project_span.len;
    let ix = PackIndex { version: 1, project: project_span, media, tiles };
    let index = ron::to_string(&ix).map_err(io::Error::other)?;
    out.write_all(index.as_bytes())?;
    out.write_all(&pos.to_le_bytes())?;
    out.write_all(&(index.len() as u64).to_le_bytes())?;
    out.write_all(TAIL)?;
    Ok(ix)
}

/// Total bytes a save will copy (for progress).
pub fn bytes_to_copy(items: &[Item]) -> u64 {
    items
        .iter()
        .map(|it| match &it.source {
            Source::File(p) => std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
            Source::Range(_, s) => s.len,
            Source::InPlace(_) => 0,
        })
        .sum()
}

/// Saves into an existing pack by appending (see the module docs). `items` may refer to
/// media already in it with [`Source::InPlace`].
pub fn write_append(path: &Path, project: &Project, items: &[Item], progress: &mut dyn FnMut(u64)) -> io::Result<PackIndex> {
    let (old, end) = read_index(path)?;
    let mut f = OpenOptions::new().write(true).open(path)?;
    // Anything after the last good footer is a broken earlier save: write over it.
    f.set_len(end)?;
    f.seek(SeekFrom::Start(end))?;
    let mut out = BufWriter::with_capacity(1 << 20, f);
    let ix = write_rest(&mut out, end, project, items, Some(&old), progress)?;
    let f = out.into_inner().map_err(|e| e.into_error())?;
    f.sync_all()?;
    Ok(ix)
}

/// Writes a new, compact pack (no [`Source::InPlace`] items). Written next to `path`
/// first and then moved over it, so a failed save never damages an existing file.
pub fn write_fresh(path: &Path, project: &Project, items: &[Item], progress: &mut dyn FnMut(u64)) -> io::Result<PackIndex> {
    if items.iter().any(|i| matches!(i.source, Source::InPlace(_))) {
        return Err(io::Error::other("in-place media needs an append save"));
    }
    let tmp = path.with_extension("hls.part");
    let result = (|| {
        let mut out = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
        out.write_all(HEAD)?;
        let ix = write_rest(&mut out, HEAD.len() as u64, project, items, None, progress)?;
        let f = out.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        Ok(ix)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Reads one media entry's bytes (for tests and small files).
pub fn read_entry(path: &Path, e: &PackEntry) -> io::Result<Vec<u8>> {
    read_span(&mut File::open(path)?, e.span)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = halos_scratch::dir().join(format!("halos-pack-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn drawings_save_once_per_tile_and_load_back() {
        use crate::paint::{BrushSpec, PaintOp, Point, paint_stroke};
        let dir = tmp("drawing");
        let pack = dir.join("D.hls");
        let mut p = Project::new("D");
        let a = p.ensure_animation();
        let d = &mut p.sequences[a].drawing;
        let layer = d.layers[0].id;
        let mut r = crate::paint::Raster::default();
        let spec = BrushSpec { kind: crate::BrushKind::Ink, op: PaintOp::Paint, color: [10, 20, 30, 255], size: 8.0, opacity: 1.0 };
        paint_stroke(&mut r, spec, 1920, 1080, &[Point { x: 100.0, y: 100.0, pressure: 1.0 }, Point { x: 400.0, y: 120.0, pressure: 1.0 }]);
        d.frames[0].set_cel(layer, r.clone());
        d.duplicate_frame(0);
        let ix = write_fresh(&pack, &p, &[], &mut |_| {}).unwrap();
        assert_eq!(ix.tiles.len(), r.tiles().count(), "a duplicated frame shares its tiles");
        let (back, _) = read_project(&pack).unwrap();
        assert_eq!(back.sequences[a].drawing, p.sequences[a].drawing);
        // Append: tiles already saved aren't written again.
        let before = std::fs::metadata(&pack).unwrap().len();
        let ix2 = write_append(&pack, &p, &[], &mut |_| {}).unwrap();
        assert_eq!(ix2.tiles, ix.tiles);
        let grew = std::fs::metadata(&pack).unwrap().len() - before;
        let tile_bytes: u64 = ix.tiles.iter().map(|t| t.span.len).sum();
        assert!(grew < ix2.project.len + 2000, "only the project text and index again ({grew} bytes, tiles are {tile_bytes})");
    }

    #[test]
    fn save_append_and_reopen() {
        let dir = tmp("roundtrip");
        let (a, b) = (dir.join("a.bin"), dir.join("b.bin"));
        std::fs::write(&a, b"first media file").unwrap();
        std::fs::write(&b, vec![7u8; 3000]).unwrap();
        let pack = dir.join("P.hls");
        let mut p = Project::new("One");
        let (ida, idb) = (Id::new(), Id::new());
        let ix = write_fresh(&pack, &p, &[Item { id: ida, name: "a.bin".into(), source: Source::File(a.clone()) }], &mut |_| {}).unwrap();
        assert!(is_pack(&pack));
        let (back, ix2) = read_project(&pack).unwrap();
        assert_eq!(back.name, "One");
        assert_eq!(ix, ix2);
        assert_eq!(read_entry(&pack, ix.entry(ida).unwrap()).unwrap(), b"first media file");

        // Append: the first file stays where it is, the second is added.
        p.name = "Two".into();
        let before = std::fs::metadata(&pack).unwrap().len();
        let items = [
            Item { id: ida, name: "a.bin".into(), source: Source::InPlace(ix.entry(ida).unwrap().span) },
            Item { id: idb, name: "b.bin".into(), source: Source::File(b.clone()) },
        ];
        let ix3 = write_append(&pack, &p, &items, &mut |_| {}).unwrap();
        assert_eq!(ix3.entry(ida).unwrap().span, ix.entry(ida).unwrap().span);
        assert!(std::fs::metadata(&pack).unwrap().len() > before + 3000);
        let (back, _) = read_project(&pack).unwrap();
        assert_eq!(back.name, "Two");
        assert_eq!(read_entry(&pack, ix3.entry(idb).unwrap()).unwrap(), vec![7u8; 3000]);

        // An interrupted save leaves junk at the end: the last good save still opens.
        let mut f = OpenOptions::new().append(true).open(&pack).unwrap();
        f.write_all(&vec![1u8; 5000]).unwrap();
        drop(f);
        let (back, _) = read_project(&pack).unwrap();
        assert_eq!(back.name, "Two");
        // ...and the next save writes over the junk.
        p.name = "Three".into();
        write_append(&pack, &p, &items[..1], &mut |_| {}).unwrap();
        assert_eq!(read_project(&pack).unwrap().0.name, "Three");

        // Save As copies media out of another pack and drops the dead space.
        let other = dir.join("Q.hls");
        let (_, ix4) = read_project(&pack).unwrap();
        let e = ix4.entry(ida).unwrap();
        let ix5 = write_fresh(&other, &p, &[Item { id: ida, name: e.name.clone(), source: Source::Range(pack.clone(), e.span) }], &mut |_| {}).unwrap();
        assert_eq!(read_entry(&other, ix5.entry(ida).unwrap()).unwrap(), b"first media file");
        let other_len = std::fs::metadata(&other).unwrap().len();
        assert!(other_len < std::fs::metadata(&pack).unwrap().len());
        assert!(ix5.dead_bytes(other_len) < 1024, "only the index and footer");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
