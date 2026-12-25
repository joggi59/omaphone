//! What the iPhone says of itself over Bluetooth, to whoever is near: that something was
//! just copied on it, and whether it is open. Never what was copied.

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Said {
    /// Whether something was copied there lately, and a number that changes with each copy
    /// (and now and then without one).
    pub copied: Option<(bool, u16)>,
    /// Whether somebody has it open.
    pub open: Option<bool>,
}

const MAKER: [u8; 2] = [0x4C, 0];
const HANDOFF: u8 = 0x0C;
const NEARBY: u8 = 0x10;

/// Pieces that each tell their length. A piece that is cut short ends them.
fn pieces(b: &[u8], length_first: bool) -> impl Iterator<Item = (u8, &[u8])> {
    let mut left = b;
    std::iter::from_fn(move || {
        let (kind, data, rest) = if length_first {
            let n = *left.first()? as usize;
            if n == 0 { return None }
            (*left.get(1)?, left.get(2..1 + n)?, left.get(1 + n..)?)
        } else {
            let n = *left.get(1)? as usize;
            (left[0], left.get(2..2 + n)?, left.get(2 + n..)?)
        };
        left = rest;
        Some((kind, data))
    })
}

pub fn said(advert: &[u8]) -> Said {
    let mut s = Said::default();
    for (_, own) in pieces(advert, true).filter(|p| p.0 == 0xFF && p.1.starts_with(&MAKER)) {
        for (kind, d) in pieces(&own[2..], false) {
            match kind {
                HANDOFF if d.len() >= 3 => s.copied = Some((d[0] & 8 != 0, u16::from_le_bytes([d[1], d[2]]))),
                NEARBY if d.len() >= 2 => s.open = Some(d[0] & 0x40 != 0),
                _ => {}
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    /// As a real one looks, with what is encrypted in it blanked.
    pub fn advert(copied: Option<(u8, u16)>, state: u8) -> Vec<u8> {
        let mut own = vec![0xFF, 0x4C, 0];
        if let Some((flag, n)) = copied { own.extend([0x0C, 14, flag]); own.extend(n.to_le_bytes()); own.extend([0; 11]) }
        own.extend([0x10, 6, state, 0x1D, 0, 0, 0, 0]);
        let mut all = vec![2, 1, 0x1A, own.len() as u8];
        all.extend(own);
        all
    }
    #[test]
    fn what_the_iphone_says() {
        assert_eq!(said(&advert(Some((8, 59223)), 0x73)), Said { copied: Some((true, 59223)), open: Some(true) });
        assert_eq!(said(&advert(Some((0, 59204)), 0x32)), Said { copied: Some((false, 59204)), open: Some(false) });
        assert_eq!(said(&advert(None, 0x35)), Said { copied: None, open: Some(false) });
        // Another maker's, and none at all.
        assert_eq!(said(&[5, 0xFF, 0x4D, 0, 0x0C, 0]), Said::default());
        assert_eq!(said(&[]), Said::default());
    }
    #[test]
    fn cut_short_or_senseless() {
        let whole = advert(Some((8, 1)), 0x73);
        for n in 0..whole.len() { said(&whole[..n]); }
        for i in 0..whole.len() { for v in [0, 1, 0x7F, 0xFF] { let mut b = whole.clone(); b[i] = v; said(&b); } }
    }
}
