//! Strict, bounded interchange subset of 8-bit Huffman progressive JPEG.
//! This is an envelope check, not an entropy decoder.
const MAX_SCANS: u32 = 16;
const MAX_SEGMENTS: usize = 96;
const MAX_PIXELS: u32 = 1_048_576;
const MAX_BYTES: usize = 2 * 1024 * 1024;

pub(super) struct Progressive {
    pub width: u32,
    pub height: u32,
    pub channels: usize,
    pub work: u32,
}

fn next_marker(data: &[u8], at: &mut usize) -> Option<u8> {
    if *data.get(*at)? != 0xff {
        return None;
    }
    while *data.get(*at)? == 0xff {
        *at += 1;
    }
    let marker = *data.get(*at)?;
    *at += 1;
    Some(marker)
}

fn scan_end(data: &[u8], at: &mut usize) -> Option<()> {
    let mut payload = false;
    loop {
        let start = *at;
        if *data.get(*at)? != 0xff {
            payload = true;
            *at += 1;
            continue;
        }
        let marker = next_marker(data, at)?;
        if marker == 0x00 && *at == start + 2 {
            payload = true;
            continue;
        }
        // No restart markers in this deliberately small supported profile.
        if !matches!(marker, 0xc4 | 0xd9 | 0xda) {
            return None;
        }
        *at = start;
        return payload.then_some(());
    }
}

fn frame(s: &[u8]) -> Option<(u32, u32, usize)> {
    if *s.first()? != 8 {
        return None;
    }
    let h = u32::from(u16::from_be_bytes(s.get(1..3)?.try_into().ok()?));
    let w = u32::from(u16::from_be_bytes(s.get(3..5)?.try_into().ok()?));
    let n = usize::from(*s.get(5)?);
    if !matches!(n, 1 | 3)
        || w == 0
        || h == 0
        || w > 2048
        || h > 2048
        || w.checked_mul(h)? > MAX_PIXELS
        || s.len() != 6 + n * 3
    {
        return None;
    }
    for (i, c) in s[6..].as_chunks::<3>().0.iter().enumerate() {
        let sampling = if n == 3 && i == 0 {
            matches!(c[1], 0x11 | 0x21 | 0x22)
        } else {
            c[1] == 0x11
        };
        if usize::from(c[0]) != i + 1 || !sampling || c[2] > 3 {
            return None;
        }
    }
    Some((w, h, n))
}

fn scan(s: &[u8], n: usize, bits: &mut [[u8; 64]; 3]) -> Option<()> {
    let len = usize::from(*s.first()?);
    if len == 0 || len > n || s.len() != 4 + len * 2 {
        return None;
    }
    let begin = usize::from(s[1 + len * 2]);
    let end = usize::from(s[2 + len * 2]);
    let approx = s[3 + len * 2];
    let (high, low) = (approx >> 4, approx & 15);
    if end > 63
        || begin > end
        || (begin == 0 && end != 0)
        || (begin != 0 && len != 1)
        || high > 4
        || low > 3
        || (high != 0 && high != low + 1)
    {
        return None;
    }
    let mut used = [false; 3];
    for c in s[1..1 + len * 2].as_chunks::<2>().0 {
        let ix = usize::from(c[0].checked_sub(1)?);
        if ix >= n || used[ix] || c[1] >> 4 > 3 || c[1] & 15 > 3 {
            return None;
        }
        used[ix] = true;
        if begin != 0 && bits[ix][0] == u8::MAX {
            return None;
        }
        let expected = if high == 0 { u8::MAX } else { high };
        for prev in &mut bits[ix][begin..=end] {
            if *prev != expected {
                return None;
            }
            *prev = low;
        }
    }
    Some(())
}

pub(super) fn profile(data: &[u8]) -> Option<Progressive> {
    if data.len() > MAX_BYTES || !data.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    let mut frame_info: Option<(u32, u32, usize)> = None;
    let mut scans = 0u32;
    let mut jfif = false;
    let mut bits = [[u8::MAX; 64]; 3];
    for _ in 0..MAX_SEGMENTS {
        let marker = next_marker(data, &mut at)?;
        if marker == 0xd9 {
            let (width, height, channels) = frame_info?;
            if !jfif
                || scans < 2
                || at != data.len()
                || bits[..channels].iter().flatten().any(|b| *b != 0)
            {
                return None;
            }
            let work = width
                .next_multiple_of(16)
                .checked_mul(height.next_multiple_of(16))?
                .checked_mul(channels as u32)?
                .checked_mul(scans)?;
            return Some(Progressive {
                width,
                height,
                channels,
                work,
            });
        }
        let length = usize::from(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
        if length < 2 {
            return None;
        }
        let s = data.get(at + 2..at + length)?;
        at += length;
        match marker {
            0xe0 if !jfif
                && frame_info.is_none()
                && s.len() == 14
                && s.starts_with(b"JFIF\0")
                && s.ends_with(&[0, 0]) =>
            {
                jfif = true;
            }
            0xc2 if frame_info.is_none() && jfif => {
                frame_info = Some(frame(s)?);
            }
            0xdb if scans == 0 => {}
            0xc4 => {}
            0xda => {
                scans += 1;
                if scans > MAX_SCANS {
                    return None;
                }
                let (_, _, n) = frame_info?;
                scan(s, n, &mut bits)?;
                scan_end(data, &mut at)?;
            }
            _ => return None,
        }
    }
    None
}
