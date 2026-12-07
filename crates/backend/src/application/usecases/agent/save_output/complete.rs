//! Tells whether a file's content is all there, for the formats where that can be seen.
//!
//! A writer that is stalled (e.g. waiting for its turn on a shared GPU) leaves a file that
//! doesn't change for a while, which the settle time alone takes for a finished one. These
//! checks only look at a few headers and the tail, never the whole file.

use std::{
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// an empty `IEND` chunk, with its crc: always the last 12 bytes of a png
const PNG_END: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Webp,
    Mp4,
}

impl Kind {
    /// `None` for the formats that can't be checked: those count as complete once stable
    pub fn of(path: &Path) -> Option<Kind> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "png" => Some(Kind::Png),
            "jpg" | "jpeg" => Some(Kind::Jpeg),
            "webp" => Some(Kind::Webp),
            "mp4" => Some(Kind::Mp4),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Complete,
    /// why it can't be taken for finished
    Incomplete(String),
}

fn incomplete(why: impl Into<String>) -> io::Result<Verdict> {
    Ok(Verdict::Incomplete(why.into()))
}

/// `len` is the size of what `file` holds
pub fn check<R: Read + Seek>(kind: Kind, file: &mut R, len: u64) -> io::Result<Verdict> {
    match kind {
        Kind::Png => png(file, len),
        Kind::Jpeg => jpeg(file, len),
        Kind::Webp => webp(file, len),
        Kind::Mp4 => mp4(file, len),
    }
}

/// Checks the file at `path`, as long as it is `len` bytes.
pub fn check_file(path: &Path, len: u64) -> io::Result<Verdict> {
    let Some(kind) = Kind::of(path) else {
        return Ok(Verdict::Complete);
    };
    let mut file = std::fs::File::open(path)?;
    check(kind, &mut file, len)
}

fn read_at<R: Read + Seek, const N: usize>(file: &mut R, at: u64) -> io::Result<[u8; N]> {
    file.seek(SeekFrom::Start(at))?;
    let mut buf = [0u8; N];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

fn png<R: Read + Seek>(file: &mut R, len: u64) -> io::Result<Verdict> {
    let min = (PNG_SIGNATURE.len() + PNG_END.len()) as u64;
    if len < min {
        return incomplete(format!("png is only {len} bytes"));
    }
    if read_at::<_, 8>(file, 0)? != PNG_SIGNATURE {
        return incomplete("not a png: wrong signature");
    }
    if read_at::<_, 12>(file, len - PNG_END.len() as u64)? != PNG_END {
        return incomplete("png has no IEND chunk at its end yet");
    }
    Ok(Verdict::Complete)
}

/// starts with the `SOI` marker and ends with `EOI`
fn jpeg<R: Read + Seek>(file: &mut R, len: u64) -> io::Result<Verdict> {
    if len < 4 {
        return incomplete(format!("jpeg is only {len} bytes"));
    }
    if read_at::<_, 2>(file, 0)? != [0xFF, 0xD8] {
        return incomplete("not a jpeg: wrong start");
    }
    if read_at::<_, 2>(file, len - 2)? != [0xFF, 0xD9] {
        return incomplete("jpeg has no end marker yet");
    }
    Ok(Verdict::Complete)
}

/// RIFF: `RIFF <size u32 le> WEBP ...`, where size counts everything after those 8 bytes
fn webp<R: Read + Seek>(file: &mut R, len: u64) -> io::Result<Verdict> {
    if len < 12 {
        return incomplete(format!("webp is only {len} bytes"));
    }
    let head = read_at::<_, 12>(file, 0)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WEBP" {
        return incomplete("not a webp: wrong header");
    }
    let declared = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]])) + 8;
    if len < declared {
        return incomplete(format!("webp has {len} of {declared} bytes"));
    }
    Ok(Verdict::Complete)
}

/// The top level boxes must follow each other exactly up to the end of the file, and one
/// of them must be `moov`: the index, which ffmpeg writes last. While the file is being
/// written, the `mdat` before it is still open ended or cut short.
fn mp4<R: Read + Seek>(file: &mut R, len: u64) -> io::Result<Verdict> {
    let mut offset = 0u64;
    let mut has_moov = false;
    while offset < len {
        if len - offset < 8 {
            return incomplete("mp4 is cut inside a box header");
        }
        let head = read_at::<_, 8>(file, offset)?;
        let name = [head[4], head[5], head[6], head[7]];
        if offset == 0 && &name != b"ftyp" {
            return incomplete("not an mp4: no ftyp box first");
        }
        let (size, header) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            // runs to the end of the file
            0 => (len - offset, 8),
            // the real size follows the name
            1 => {
                if len - offset < 16 {
                    return incomplete("mp4 is cut inside a box header");
                }
                let big = read_at::<_, 8>(file, offset + 8)?;
                (u64::from_be_bytes(big), 16)
            }
            n => (u64::from(n), 8),
        };
        let label = String::from_utf8_lossy(&name).into_owned();
        if size < header {
            return incomplete(format!("mp4 has a broken `{label}` box"));
        }
        if size > len - offset {
            return incomplete(format!("mp4 is cut inside its `{label}` box"));
        }
        has_moov |= &name == b"moov";
        offset += size;
    }
    if !has_moov {
        return incomplete("mp4 has no moov box yet");
    }
    Ok(Verdict::Complete)
}

#[cfg(test)]
pub mod tests {
    use std::io::Cursor;

    use super::*;

    pub fn png_bytes(body: &[u8]) -> Vec<u8> {
        [&PNG_SIGNATURE[..], body, &PNG_END[..]].concat()
    }

    pub fn webp_bytes(body: &[u8]) -> Vec<u8> {
        let size = (body.len() + 4) as u32;
        [b"RIFF", &size.to_le_bytes()[..], b"WEBP", body].concat()
    }

    fn mp4_box(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = (body.len() + 8) as u32;
        [&size.to_be_bytes()[..], name, body].concat()
    }

    /// `ftyp`, `mdat`, `moov`: how ffmpeg leaves a finished file
    pub fn mp4_bytes(frames: &[u8]) -> Vec<u8> {
        [
            mp4_box(b"ftyp", b"isom0000"),
            mp4_box(b"mdat", frames),
            mp4_box(b"moov", b"index"),
        ]
        .concat()
    }

    fn verdict(kind: Kind, bytes: &[u8]) -> Verdict {
        check(kind, &mut Cursor::new(bytes), bytes.len() as u64).unwrap()
    }

    fn is_incomplete(kind: Kind, bytes: &[u8]) -> bool {
        matches!(verdict(kind, bytes), Verdict::Incomplete(_))
    }

    #[test]
    fn kinds_follow_the_extension() {
        assert_eq!(Kind::of(Path::new("a/b.PNG")), Some(Kind::Png));
        assert_eq!(Kind::of(Path::new("b.webp")), Some(Kind::Webp));
        assert_eq!(Kind::of(Path::new("b.mp4")), Some(Kind::Mp4));
        assert_eq!(Kind::of(Path::new("b.jpg")), Some(Kind::Jpeg));
        assert_eq!(Kind::of(Path::new("b.JPEG")), Some(Kind::Jpeg));
        assert_eq!(Kind::of(Path::new("b.gif")), None);
        assert_eq!(Kind::of(Path::new("png")), None);
    }

    #[test]
    fn png_is_complete_only_with_its_end() {
        let png = png_bytes(b"pixels pixels pixels");
        assert_eq!(verdict(Kind::Png, &png), Verdict::Complete);
        for cut in [0, 5, 19, png.len() - 1, png.len() - 12] {
            assert!(is_incomplete(Kind::Png, &png[..cut]), "cut at {cut}");
        }
        assert!(is_incomplete(Kind::Png, &[b'x'; 64]));
    }

    #[test]
    fn jpeg_is_complete_only_with_its_end() {
        let jpeg = [&[0xFF, 0xD8][..], b"pixels pixels", &[0xFF, 0xD9]].concat();
        assert_eq!(verdict(Kind::Jpeg, &jpeg), Verdict::Complete);
        for cut in [0, 3, jpeg.len() - 1, jpeg.len() - 2] {
            assert!(is_incomplete(Kind::Jpeg, &jpeg[..cut]), "cut at {cut}");
        }
    }

    #[test]
    fn webp_is_complete_when_its_declared_size_is_there() {
        let webp = webp_bytes(b"VP8 pixels pixels");
        assert_eq!(verdict(Kind::Webp, &webp), Verdict::Complete);
        for cut in [0, 11, 12, webp.len() - 1] {
            assert!(is_incomplete(Kind::Webp, &webp[..cut]), "cut at {cut}");
        }
        assert!(is_incomplete(Kind::Webp, &[b'x'; 64]));
    }

    #[test]
    fn mp4_is_complete_when_its_boxes_end_with_the_index() {
        let mp4 = mp4_bytes(&[7u8; 100]);
        assert_eq!(verdict(Kind::Mp4, &mp4), Verdict::Complete);
        // cut anywhere before the end
        for cut in 0..mp4.len() {
            assert!(is_incomplete(Kind::Mp4, &mp4[..cut]), "cut at {cut}");
        }
    }

    #[test]
    fn mp4_still_being_written_is_incomplete() {
        // ffmpeg's open ended `mdat` (size 0) with no index after it
        let growing = [
            mp4_box(b"ftyp", b"isom0000"),
            vec![0, 0, 0, 0],
            b"mdat".to_vec(),
            vec![9; 50],
        ]
        .concat();
        assert!(is_incomplete(Kind::Mp4, &growing));
        // the same, with the size already written but the data not all there
        let mut short = mp4_bytes(&[7u8; 100]);
        short.truncate(short.len() - 20);
        assert!(is_incomplete(Kind::Mp4, &short));
        assert!(is_incomplete(Kind::Mp4, &[b'x'; 64]));
    }

    #[test]
    fn mp4_with_the_index_first_and_a_64_bit_mdat_is_complete() {
        let data = [9u8; 40];
        let big = [&(data.len() as u64 + 16).to_be_bytes()[..]].concat();
        let mdat = [&1u32.to_be_bytes()[..], b"mdat", &big, &data].concat();
        let mp4 = [
            mp4_box(b"ftyp", b"isom0000"),
            mp4_box(b"moov", b"index"),
            mdat,
        ]
        .concat();
        assert_eq!(verdict(Kind::Mp4, &mp4), Verdict::Complete);
    }

    #[test]
    fn a_file_on_disk_is_checked_by_its_extension() {
        let dir = std::env::temp_dir().join(format!("complete-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (png, other) = (dir.join("a.png"), dir.join("a.gif"));
        std::fs::write(&png, b"half a png").unwrap();
        std::fs::write(&other, b"anything").unwrap();
        let on_disk = |p: &Path| check_file(p, std::fs::metadata(p).unwrap().len()).unwrap();
        let (png_verdict, other_verdict) = (on_disk(&png), on_disk(&other));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(png_verdict, Verdict::Incomplete(_)));
        assert_eq!(other_verdict, Verdict::Complete);
    }
}
