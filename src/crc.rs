//! CRC-32 as zlib computes it, run forwards and backwards.

const POLYNOMIAL: u32 = 0xEDB8_8320;

pub fn of(data: &[u8]) -> u32 {
    !forward(u32::MAX, data)
}

/// Every way to fill the eight bytes at `at` so that all of `data` hashes to `target`: the first
/// four are free and decide the last four.
///
/// Feeding four bytes to the register is feeding four zeros to the register xored with them, so
/// running it backwards from the wanted end to just before those four gives them away.
pub fn fills(data: &[u8], at: usize, target: u32) -> Option<impl Iterator<Item = [u8; 8]> + use<>> {
    let (before, rest) = data.split_at_checked(at)?;
    let start = forward(u32::MAX, before);
    let wanted = backward(backward(!target, rest.get(8..)?), &[0; 4]);
    Some((0..=u32::MAX).map(move |free| {
        let decided = wanted ^ forward(start, &free.to_le_bytes());
        (u64::from(decided) << 32 | u64::from(free)).to_le_bytes()
    }))
}

/// The register after `data` has passed through it.
fn forward(register: u32, data: &[u8]) -> u32 {
    let step = |bits: u32, _| if bits & 1 == 0 { bits >> 1 } else { (bits >> 1) ^ POLYNOMIAL };
    data.iter().fold(register, |register, &byte| (0..8).fold(register ^ u32::from(byte), step))
}

/// The register before `data` passed through it. The polynomial's top bit is set, so the top bit
/// of a register tells whether the step that produced it xored the polynomial in.
fn backward(register: u32, data: &[u8]) -> u32 {
    let step = |bits: u32, _| if bits >> 31 == 0 { bits << 1 } else { ((bits ^ POLYNOMIAL) << 1) | 1 };
    data.iter().rev().fold(register, |register, &byte| (0..8).fold(register, step) ^ u32::from(byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_standard_check_value() {
        assert_eq!(of(b"123456789"), 0xCBF4_3926);
        assert_eq!(of(b""), 0);
    }

    #[test]
    fn every_fill_reaches_the_target() {
        let original: Vec<u8> = (0..=255).collect();
        for at in [0, 1, 100, 248] {
            for target in [0, 0x3E29_255F, u32::MAX] {
                let fills: Vec<_> = fills(&original, at, target).unwrap().take(3).collect();
                assert_eq!(
                    fills.iter().map(|fill| fill[..4].to_vec()).collect::<Vec<_>>(),
                    [[0; 4], [1, 0, 0, 0], [2, 0, 0, 0]]
                );
                for fill in fills {
                    let mut data = original.clone();
                    data[at..at + 8].copy_from_slice(&fill);
                    assert_eq!(of(&data), target);
                }
            }
        }
    }

    #[test]
    fn a_gap_past_the_end_is_refused() {
        assert!(fills(&[0; 8], 1, 0).is_none());
        assert!(fills(&[0; 8], 9, 0).is_none());
    }
}
