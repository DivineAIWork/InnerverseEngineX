//! The cover picture inside a finished MP4 (the `covr` item that phones, file managers and players show for a file).
//! The index of the video (`moov`, which ffmpeg was told to write first) gets the picture, every offset moves by the bytes
//! that were added, and the rest of the file stays as it is.

/// The index of a long video is a few hundred KB; more than this is not one of ours.
const MAX_HEAD: usize = 64 << 20;
const MAX_COVER: usize = 8 << 20;

/// One box: its four letters, where it starts, where its content starts and where it ends.
struct Found {
    name: [u8; 4],
    at: usize,
    body: usize,
    end: usize,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|x| u32::from_be_bytes(x.try_into().expect("four bytes")))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 8).map(|x| u64::from_be_bytes(x.try_into().expect("eight bytes")))
}

/// The box header at `at`: (name, header length, whole size). Size 0 (to the end of the file) is not accepted.
fn header(b: &[u8], at: usize) -> Option<([u8; 4], usize, u64)> {
    let name: [u8; 4] = b.get(at + 4..at + 8)?.try_into().ok()?;
    let (head, size) = match u32_at(b, at)? {
        1 => (16, u64_at(b, at + 8)?),
        n => (8, u64::from(n)),
    };
    (size >= head as u64).then_some((name, head, size))
}

fn boxes(b: &[u8]) -> Option<Vec<Found>> {
    let (mut at, mut out) = (0, vec![]);
    while at < b.len() {
        let (name, head, size) = header(b, at)?;
        let end = at.checked_add(usize::try_from(size).ok()?).filter(|e| *e <= b.len())?;
        out.push(Found { name, at, body: at + head, end });
        at = end;
    }
    Some(out)
}

fn make(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(name);
    v.extend_from_slice(body);
    v
}

/// `body` (the content of a box) with its child `name` changed by `f`, or added at the end when there is none.
fn with_child(body: &[u8], name: &[u8; 4], f: impl FnOnce(Option<&[u8]>) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let mut out = vec![];
    let list = boxes(body)?;
    let have = list.iter().position(|x| &x.name == name);
    let new = make(name, &f(have.map(|i| &body[list[i].body..list[i].end]))?);
    for (i, x) in list.iter().enumerate() {
        out.extend_from_slice(if have == Some(i) { &new } else { &body[x.at..x.end] });
    }
    if have.is_none() {
        out.extend_from_slice(&new);
    }
    Some(out)
}

/// JPEG is 13 and PNG is 14 in the item's data box; nothing else is allowed there.
fn picture_type(cover: &[u8]) -> Option<u32> {
    if cover.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(13)
    } else if cover.starts_with(b"\x89PNG") {
        Some(14)
    } else {
        None
    }
}

/// Adds `delta` to every chunk offset below this box content.
fn shift(b: &mut [u8], delta: u64) -> Option<()> {
    let list = boxes(b)?;
    for x in list {
        match &x.name {
            b"trak" | b"mdia" | b"minf" | b"stbl" => shift(&mut b[x.body..x.end], delta)?,
            b"stco" => {
                let n = u32_at(b, x.body + 4)? as usize;
                for i in 0..n {
                    let at = x.body + 8 + i * 4;
                    let v = u32::try_from(u64::from(u32_at(&b[..x.end], at)?) + delta).ok()?;
                    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
                }
            }
            b"co64" => {
                let n = u32_at(b, x.body + 4)? as usize;
                for i in 0..n {
                    let at = x.body + 8 + i * 8;
                    let v = u64_at(&b[..x.end], at)? + delta;
                    b[at..at + 8].copy_from_slice(&v.to_be_bytes());
                }
            }
            _ => {}
        }
    }
    Some(())
}

/// The whole `moov` box with the picture in `udta/meta/ilst/covr` (a picture that is there already is replaced), and the
/// chunk offsets moved for media that comes after it.
fn with_cover(moov: &[u8], cover: &[u8]) -> Option<Vec<u8>> {
    let (_, head, _) = header(moov, 0)?;
    let mut data = picture_type(cover)?.to_be_bytes().to_vec();
    data.extend_from_slice(&[0; 4]);
    data.extend_from_slice(cover);
    let item = make(b"data", &data);
    let body = with_child(&moov[head..], b"udta", |udta| {
        with_child(udta.unwrap_or(&[]), b"meta", |meta| {
            // A full box: four bytes of version and flags, then its children.
            let mut hdlr = vec![0; 8];
            hdlr.extend_from_slice(b"mdirappl");
            hdlr.extend_from_slice(&[0; 9]);
            let new = [vec![0; 4], make(b"hdlr", &hdlr)].concat();
            let meta = meta.filter(|m| m.len() >= 4).unwrap_or(&new);
            let inner = with_child(&meta[4..], b"ilst", |ilst| with_child(ilst.unwrap_or(&[]), b"covr", |_| Some(item)))?;
            Some([&meta[..4], &inner].concat())
        })
    })?;
    let mut out = make(b"moov", &body);
    let delta = (out.len() as u64).checked_sub(moov.len() as u64)?;
    shift(&mut out[8..], delta)?;
    Some(out)
}

/// What to do with the first bytes of a file.
enum Head {
    More,
    /// The index comes after the media (or the file is not an MP4): it is left as it is.
    No,
    Ready { new: Vec<u8>, used: usize },
}

fn head(b: &[u8], cover: &[u8]) -> Head {
    let mut at = 0;
    loop {
        let Some((name, _, size)) = header(b, at) else {
            return if b.len() >= at + 16 { Head::No } else { Head::More };
        };
        let Some(end) = usize::try_from(size).ok().and_then(|s| at.checked_add(s)) else { return Head::No };
        match &name {
            b"mdat" | b"moof" => return Head::No,
            b"moov" if b.len() >= end => {
                return match with_cover(&b[at..end], cover) {
                    Some(m) => Head::Ready { new: [&b[..at], &m].concat(), used: end },
                    None => Head::No,
                };
            }
            b"moov" => return if end > MAX_HEAD { Head::No } else { Head::More },
            b"ftyp" | b"free" | b"skip" | b"uuid" | b"wide" => at = end,
            _ => return Head::No,
        }
        if at >= b.len() {
            return if at > MAX_HEAD { Head::No } else { Head::More };
        }
    }
}

/// The video with the cover in it, or None when it cannot take one.
pub fn embed(mp4: &[u8], cover: &[u8]) -> Option<Vec<u8>> {
    if cover.len() > MAX_COVER { return None }
    match head(mp4, cover) {
        Head::Ready { new, used } => Some([&new, &mp4[used..]].concat()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(meta: bool) -> Vec<u8> {
        let stco = |v: u32| [&[0; 4][..], &1u32.to_be_bytes(), &v.to_be_bytes()].concat();
        let co64 = |v: u64| [&[0; 4][..], &1u32.to_be_bytes(), &v.to_be_bytes()].concat();
        let trak = |b: Vec<u8>| make(b"trak", &make(b"mdia", &make(b"minf", &make(b"stbl", &b))));
        let ftyp = make(b"ftyp", b"isom0000");
        let build = |at: u32| {
            let mut m = [make(b"mvhd", &[7; 20]), trak(make(b"stco", &stco(at))), trak(make(b"co64", &co64(u64::from(at) + 2)))].concat();
            if meta {
                let ilst = make(b"ilst", &make(b"\xa9too", &make(b"data", b"\0\0\0\x01\0\0\0\0Lavf")));
                m.extend(make(b"udta", &make(b"meta", &[vec![0; 4], make(b"hdlr", &[0; 25]), ilst].concat())));
            }
            make(b"moov", &m)
        };
        let at = (ftyp.len() + build(0).len() + 8) as u32;
        [ftyp, build(at), make(b"mdat", b"ABCDEF")].concat()
    }

    fn find(b: &[u8], w: &[u8]) -> usize {
        b.windows(w.len()).position(|x| x == w).unwrap()
    }

    #[test]
    fn a_cover_goes_in_and_the_media_is_still_found() {
        let jpeg = [&[0xff, 0xd8, 0xff, 0xe0][..], &[9; 300]].concat();
        for meta in [false, true] {
            let before = file(meta);
            let after = embed(&before, &jpeg).unwrap();
            let covr = find(&after, b"covr");
            assert_eq!(&after[covr + 8..covr + 16], b"data\0\0\0\x0d");
            assert_eq!(&after[covr + 20..covr + 20 + jpeg.len()], &jpeg[..]);
            assert_eq!(after.windows(4).any(|w| w == b"Lavf"), meta, "other facts stay");
            // Both kinds of offsets point at the same letters as before.
            let s = u32_at(&after, find(&after, b"stco") + 12).unwrap() as usize;
            let c = u64_at(&after, find(&after, b"co64") + 12).unwrap() as usize;
            assert_eq!((&after[s..s + 2], &after[c..c + 2]), (&b"AB"[..], &b"CD"[..]));
            // Every box still ends where the next one starts.
            assert_eq!(boxes(&after).unwrap().len(), 3);
            // A second picture takes the place of the first.
            let png = [&b"\x89PNG"[..], &[1; 400]].concat();
            let again = embed(&after, &png).unwrap();
            assert_eq!(again.windows(4).filter(|w| w == b"covr").count(), 1);
            let s = u32_at(&again, find(&again, b"stco") + 12).unwrap() as usize;
            assert_eq!(&again[s..s + 2], b"AB");
        }
    }

    #[test]
    fn a_file_that_cannot_take_one_is_left_alone() {
        let jpeg = [0xff, 0xd8, 0xff, 0xe0];
        let f = file(true);
        assert!(embed(&f, b"RIFFxxxxWEBP").is_none());
        assert!(embed(b"not a video at all, just words", &jpeg).is_none());
        // The index after the media (not written for streaming).
        assert!(embed(&[make(b"ftyp", b"isom"), make(b"mdat", b"AB"), make(b"moov", b"")].concat(), &jpeg).is_none());
        assert!(matches!(head(&f[..40], &jpeg), Head::More));
        assert!(matches!(head(&[], &jpeg), Head::More));
    }
}
