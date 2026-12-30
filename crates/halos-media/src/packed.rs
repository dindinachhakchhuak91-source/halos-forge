//! Media stored inside a `.hls` project file, read in place.
//!
//! Such media has a path of the form `hlspack|<offset>|<length>|<pack file>|<name>`
//! (`|` can't appear in Windows file names). FFmpeg reads it through its `subfile`
//! protocol and pictures are read from the byte range, so nothing is ever unpacked.
//! The original name is last, so extension checks on the path still work.

use std::io::{Read, Seek, SeekFrom};

const PREFIX: &str = "hlspack|";

/// Where a packed media file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed<'a> {
    pub pack: &'a str,
    pub offset: u64,
    pub len: u64,
    pub name: &'a str,
}

/// The path that refers to `len` bytes at `offset` of `pack`.
pub fn path(pack: &str, offset: u64, len: u64, name: &str) -> String {
    format!("{PREFIX}{offset}|{len}|{pack}|{name}")
}

pub fn parse(path: &str) -> Option<Packed<'_>> {
    let rest = path.strip_prefix(PREFIX)?;
    let mut it = rest.splitn(4, '|');
    let offset = it.next()?.parse().ok()?;
    let len = it.next()?.parse().ok()?;
    let pack = it.next()?;
    let name = it.next()?;
    Some(Packed { pack, offset, len, name })
}

/// What to give FFmpeg's `-i` (or ffprobe) for a media path.
pub fn ffmpeg_input(path: &str) -> String {
    match parse(path) {
        Some(p) => format!("subfile,,start,{},end,{},,:file:{}", p.offset, p.offset + p.len, p.pack),
        None => path.to_string(),
    }
}

/// The whole file's bytes (for pictures).
pub fn read(path: &str) -> std::io::Result<Vec<u8>> {
    match parse(path) {
        Some(p) => {
            let mut f = std::fs::File::open(p.pack)?;
            f.seek(SeekFrom::Start(p.offset))?;
            let mut buf = vec![0u8; usize::try_from(p.len).map_err(|_| std::io::Error::other("file too large"))?];
            f.read_exact(&mut buf)?;
            Ok(buf)
        }
        None => std::fs::read(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        let p = path(r"D:\Work\My Project.hls", 8, 1234, "clip.mp4");
        assert_eq!(parse(&p), Some(Packed { pack: r"D:\Work\My Project.hls", offset: 8, len: 1234, name: "clip.mp4" }));
        assert!(p.to_ascii_lowercase().ends_with(".mp4"));
        assert_eq!(ffmpeg_input(&p), r"subfile,,start,8,end,1242,,:file:D:\Work\My Project.hls");
        assert_eq!(ffmpeg_input(r"C:\a.mp4"), r"C:\a.mp4");
        assert_eq!(parse(r"C:\a.mp4"), None);
    }
}
