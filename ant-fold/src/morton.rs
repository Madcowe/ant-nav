//! Z-order (Morton) bit-interleaving core.
//!
//! Works directly on the 32-byte `[u8; 32]` representation of a `XorName`.
//! Bits are numbered 0 (LSB of byte 31) through 255 (MSB of byte 0).

/// Read a single bit from a 32-byte big-endian array.
///
/// `bit_index` 0 is the LSB of byte 31; `bit_index` 255 is the MSB of byte 0.
#[inline]
fn get_bit(bytes: &[u8; 32], bit_index: usize) -> bool {
    assert!(bit_index < 256, "bit_index {bit_index} out of range");
    let byte_idx = 31 - (bit_index / 8);
    let bit_within_byte = bit_index % 8;
    (bytes[byte_idx] >> bit_within_byte) & 1 == 1
}

/// Set a single bit in a 32-byte big-endian array.
#[inline]
fn set_bit(bytes: &mut [u8; 32], bit_index: usize, value: bool) {
    assert!(bit_index < 256, "bit_index {bit_index} out of range");
    let byte_idx = 31 - (bit_index / 8);
    let bit_within_byte = bit_index % 8;
    if value {
        bytes[byte_idx] |= 1 << bit_within_byte;
    } else {
        bytes[byte_idx] &= !(1 << bit_within_byte);
    }
}

/// Compute how many bits each axis gets for a given number of dimensions.
///
/// The 256 bits are distributed as evenly as possible:
/// - Base bits per axis: `256 / n`
/// - The first `256 % n` axes each get one extra bit
///
/// Returns a Vec of length `n`. Uses `u16` because a single axis can hold
/// up to 256 bits (when n=1), which exceeds `u8::MAX`.
///
/// # Panics
/// Debug-only assertion that `n > 0`. Callers must validate first.
pub fn compute_bits_per_axis(n: usize) -> Vec<u16> {
    debug_assert!(n > 0, "compute_bits_per_axis: n must be > 0");
    let base = (256 / n) as u16;
    let extra = 256 % n;
    (0..n)
        .map(|i| if i < extra { base + 1 } else { base })
        .collect()
}

/// De-interleave: extract N axis values from a 256-bit XorName.
///
/// Bits are dealt round-robin: bit 0 → axis 0, bit 1 → axis 1, …,
/// bit N → axis 0 again, etc.
///
/// Each axis value is returned as a `u128`. For `n >= 2` each axis gets
/// at most 128 bits, so there is no truncation. For `n == 1` the single
/// axis gets 256 bits but only the lower 128 are captured in the `u128`.
pub fn deinterleave(bytes: &[u8; 32], n: usize) -> Vec<u128> {
    let bpa = compute_bits_per_axis(n);
    let mut axes: Vec<u128> = vec![0; n];
    // Track the current bit position within each axis.
    let mut axis_bit: Vec<u16> = vec![0; n];

    for bit_idx in 0..256usize {
        let axis = bit_idx % n;
        if axis_bit[axis] < bpa[axis] {
            // Only store into u128 if the bit position fits (< 128).
            if axis_bit[axis] < 128 && get_bit(bytes, bit_idx) {
                axes[axis] |= 1u128 << axis_bit[axis] as u32;
            }
            axis_bit[axis] += 1;
        }
    }

    axes
}

/// Interleave: reconstruct a 256-bit value from N axis coordinates.
///
/// The inverse of `deinterleave`.
pub fn interleave(axes: &[u128], bpa: &[u16]) -> [u8; 32] {
    let n = axes.len();
    let mut bytes = [0u8; 32];
    let mut axis_bit: Vec<u16> = vec![0; n];

    for bit_idx in 0..256usize {
        let axis = bit_idx % n;
        if axis_bit[axis] < bpa[axis] {
            let val = if axis_bit[axis] < 128 {
                (axes[axis] >> axis_bit[axis] as u32) & 1 == 1
            } else {
                false // bits beyond 128 are zero (u128 limit)
            };
            set_bit(&mut bytes, bit_idx, val);
            axis_bit[axis] += 1;
        }
    }

    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_set_bit_roundtrip() {
        let mut buf = [0u8; 32];
        for i in 0..256 {
            assert!(!get_bit(&buf, i));
            set_bit(&mut buf, i, true);
            assert!(get_bit(&buf, i));
            set_bit(&mut buf, i, false);
            assert!(!get_bit(&buf, i));
        }
    }

    #[test]
    fn bit_zero_is_lsb_of_last_byte() {
        let mut buf = [0u8; 32];
        set_bit(&mut buf, 0, true);
        assert_eq!(buf[31], 1); // LSB of last byte
    }

    #[test]
    fn bit_255_is_msb_of_first_byte() {
        let mut buf = [0u8; 32];
        set_bit(&mut buf, 255, true);
        assert_eq!(buf[0], 128); // MSB of first byte
    }

    #[test]
    fn bits_per_axis_evenly_divisible() {
        // 256 / 8 = 32 exactly
        let bpa = compute_bits_per_axis(8);
        assert_eq!(bpa.len(), 8);
        assert!(bpa.iter().all(|&b| b == 32));
    }

    #[test]
    fn bits_per_axis_with_remainder() {
        // 256 / 3 = 85 remainder 1 → first axis gets 86, rest get 85
        let bpa = compute_bits_per_axis(3);
        assert_eq!(bpa, vec![86, 85, 85]);
        assert_eq!(bpa.iter().map(|&b| b as usize).sum::<usize>(), 256);
    }

    #[test]
    fn bits_per_axis_single_dimension() {
        let bpa = compute_bits_per_axis(1);
        assert_eq!(bpa, vec![256]);
    }

    #[test]
    fn deinterleave_interleave_roundtrip_2d() {
        let bytes: [u8; 32] = [
            0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89,
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
            0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00,
            0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0,
        ];
        let axes = deinterleave(&bytes, 2);
        let reconstructed = interleave(&axes, &compute_bits_per_axis(2));
        assert_eq!(bytes, reconstructed);
    }

    #[test]
    fn deinterleave_interleave_roundtrip_3d() {
        let bytes: [u8; 32] = [
            0xFF, 0x00, 0xAA, 0x55, 0xCC, 0x33, 0x99, 0x66,
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
            0xDE, 0xAD, 0xBE, 0xEF, 0xCA, 0xFE, 0xBA, 0xBE,
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
        ];
        let axes = deinterleave(&bytes, 3);
        let reconstructed = interleave(&axes, &compute_bits_per_axis(3));
        assert_eq!(bytes, reconstructed);
    }

    #[test]
    fn deinterleave_all_zeros() {
        let bytes = [0u8; 32];
        for n in 1..=128 {
            let axes = deinterleave(&bytes, n);
            assert!(axes.iter().all(|&v| v == 0));
        }
    }

    #[test]
    fn deinterleave_all_ones() {
        let bytes = [0xFF; 32];
        let bpa = compute_bits_per_axis(4);
        let axes = deinterleave(&bytes, 4);
        for (i, &val) in axes.iter().enumerate() {
            // Each axis should have all its bits set
            let expected = (1u128 << bpa[i] as u32) - 1;
            assert_eq!(val, expected);
        }
    }

    #[test]
    fn roundtrip_256_dimensions() {
        // Each axis gets exactly 1 bit
        let mut bytes = [0u8; 32];
        // Set some bits
        bytes[0] = 0b10101010;
        bytes[31] = 0b01010101;
        let axes = deinterleave(&bytes, 256);
        assert_eq!(axes.len(), 256);
        assert!(axes.iter().all(|&v| v == 0 || v == 1));
        let reconstructed = interleave(&axes, &compute_bits_per_axis(256));
        assert_eq!(bytes, reconstructed);
    }
}
