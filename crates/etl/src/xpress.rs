//! Plain LZ77 ("XPRESS" without Huffman, [MS-XCA] 2.4), which Windows uses for compressed buffers.

/// Appends the unpacked bytes to `out`, never more than `max`. Stops quietly at damage:
/// what came out so far is still good.
pub(crate) fn unpack(src: &[u8], max: usize, out: &mut Vec<u8>) {
    let start = out.len();
    let end = start + max;
    let (mut at, mut flags, mut left) = (0usize, 0u32, 0u32);
    // Two matches share one byte for their longer lengths; this is where the second half waits.
    let mut half: Option<u8> = None;
    while out.len() < end {
        if left == 0 {
            let Some(f) = src.get(at..at + 4) else { return };
            flags = u32::from_le_bytes([f[0], f[1], f[2], f[3]]);
            at += 4;
            left = 32;
        }
        left -= 1;
        if flags >> left & 1 == 0 {
            let Some(&b) = src.get(at) else { return };
            out.push(b);
            at += 1;
            continue;
        }
        let Some(m) = src.get(at..at + 2) else { return };
        let m = u16::from_le_bytes([m[0], m[1]]) as usize;
        at += 2;
        let (mut len, back) = (m & 7, (m >> 3) + 1);
        if len == 7 {
            len = match half.take() {
                Some(h) => h as usize,
                None => {
                    let Some(&b) = src.get(at) else { return };
                    at += 1;
                    half = Some(b >> 4);
                    b as usize & 15
                }
            };
            if len == 15 {
                let Some(&b) = src.get(at) else { return };
                at += 1;
                len = b as usize;
                if len == 255 {
                    let Some(w) = src.get(at..at + 2) else { return };
                    at += 2;
                    len = u16::from_le_bytes([w[0], w[1]]) as usize;
                    if len == 0 {
                        let Some(w) = src.get(at..at + 4) else { return };
                        at += 4;
                        len = u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize;
                    }
                    if len < 22 {
                        return;
                    }
                    len -= 22;
                }
                len += 15;
            }
            len += 7;
        }
        len = (len + 3).min(end - out.len());
        let Some(from) = out.len().checked_sub(back).filter(|&f| f >= start) else { return };
        if back >= len {
            out.extend_from_within(from..from + len);
        } else {
            for i in from..from + len {
                out.push(out[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn un(src: &[u8], max: usize) -> Vec<u8> {
        let mut v = vec![];
        unpack(src, max, &mut v);
        v
    }

    /// The two worked examples in [MS-XCA] 3.1.
    #[test]
    fn microsofts_examples() {
        let abc = [0x3f, 0, 0, 0, b'a', b'b', b'c', b'd', b'e', b'f', b'g', b'h', b'i', b'j', b'k', b'l', b'm', b'n', b'o', b'p', b'q', b'r', b's', b't', b'u', b'v', b'w', b'x', b'y', b'z'];
        assert_eq!(un(&abc, 26), b"abcdefghijklmnopqrstuvwxyz");
        let abc300 = [0xff, 0xff, 0xff, 0x1f, b'a', b'b', b'c', 0x17, 0, 0x0f, 0xff, 0x26, 1];
        assert_eq!(un(&abc300, 300), b"abc".repeat(100));
    }

    #[test]
    fn damage_stops_quietly() {
        assert_eq!(un(&[], 10), b"");
        // A match before anything was written.
        assert_eq!(un(&[0, 0, 0, 0x80, 0, 0], 10), b"");
        // Cut in the middle of the literals.
        assert_eq!(un(&[0, 0, 0, 0, b'x', b'y'], 10), b"xy");
        // A length of four billion stops at the limit.
        assert_eq!(un(&[0, 0, 0, 0x40, b'x', 7, 0, 15, 255, 0, 0, 255, 255, 255, 255], 50), vec![b'x'; 50]);
    }
}
