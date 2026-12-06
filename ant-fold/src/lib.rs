//! # ant-fold
//!
//! Deterministic mapping between Autonomi `XorName` addresses (256-bit) and
//! N-dimensional coordinates using Z-order (Morton) bit-interleaving.
//!
//! ## Quick Start
//!
//! ```
//! use xor_name::XorName;
//! use ant_fold::{fold, unfold};
//!
//! // Fold a XorName into 3D coordinates
//! let name = XorName::from_content(b"hello world");
//! let coords = fold(&name, 3).unwrap();
//! assert_eq!(coords.len(), 3);
//!
//! // Unfold back to the original XorName
//! let recovered = unfold(&coords, 3).unwrap();
//! assert_eq!(name, recovered);
//! ```

pub mod error;
mod morton;

pub use error::{FoldError, Result};

use xor_name::XorName;

/// Fold a `XorName` into N-dimensional coordinates via Z-order encoding.
///
/// Bits from the 256-bit XorName are dealt round-robin across the axes:
/// bit 0 → axis 0, bit 1 → axis 1, …, bit N → axis 0, etc.
///
/// Each axis receives ⌊256/N⌋ bits; the first `256 % N` axes get one extra
/// bit to keep the shape as square as possible.
///
/// # Arguments
/// * `name` — the `XorName` to fold
/// * `dimensions` — number of output dimensions (2..=256)
///
/// # Returns
/// A `Vec<u128>` of length `dimensions`, one coordinate per axis.
///
/// # Errors
/// Returns [`FoldError::InvalidDimensions`] if `dimensions` is < 2 or > 256.
/// `dimensions == 1` is rejected because 256 bits cannot fit in a single `u128`.
pub fn fold(name: &XorName, dimensions: usize) -> Result<Vec<u128>> {
    validate_dimensions(dimensions)?;
    Ok(morton::deinterleave(&name.0, dimensions))
}

/// Unfold N-dimensional `u128` coordinates back into a `XorName`.
///
/// The inverse of [`fold`]. The `dimensions` parameter must match the number
/// of dimensions originally used to fold.
///
/// # Arguments
/// * `coords` — the axis coordinates produced by `fold`
/// * `dimensions` — the number of dimensions (must equal `coords.len()`)
///
/// # Errors
/// - [`FoldError::InvalidDimensions`] if `dimensions` is < 2 or > 256.
/// - [`FoldError::CoordinateLengthMismatch`] if `dimensions` doesn't match `coords.len()`.
/// - [`FoldError::CoordinateOverflow`] if any coordinate exceeds its bit budget.
pub fn unfold(coords: &[u128], dimensions: usize) -> Result<XorName> {
    validate_dimensions(dimensions)?;
    if coords.len() != dimensions {
        return Err(FoldError::CoordinateLengthMismatch {
            expected: dimensions,
            got: coords.len(),
        });
    }

    let bpa = morton::compute_bits_per_axis(dimensions);

    // Validate that no coordinate exceeds its bit budget.
    for (i, (&val, &bits)) in coords.iter().zip(bpa.iter()).enumerate() {
        if bits < 128 {
            let max_val = (1u128 << bits as u32) - 1;
            if val > max_val {
                return Err(FoldError::CoordinateOverflow {
                    axis: i,
                    max_bits: bits,
                });
            }
        }
        // If bits >= 128, any u128 value is valid (full range).
    }

    let bytes = morton::interleave(coords, &bpa);
    Ok(XorName(bytes))
}

/// Fold a `XorName` and return coordinates normalised to `[0.0, 1.0)`.
///
/// Each axis value is divided by `2^bits_for_that_axis` to produce a
/// floating-point fraction. Useful for visualisation where exact round-trip
/// fidelity isn't required.
///
/// # Errors
/// Returns [`FoldError::InvalidDimensions`] if `dimensions` is < 2 or > 256.
pub fn fold_normalised(name: &XorName, dimensions: usize) -> Result<Vec<f64>> {
    validate_dimensions(dimensions)?;
    let coords = morton::deinterleave(&name.0, dimensions);
    let bpa = morton::compute_bits_per_axis(dimensions);

    /// Largest f64 strictly less than 1.0 — prevents rounding up to 1.0
    /// for axes with > 53 bits where f64 precision is lost.
    const JUST_UNDER_ONE: f64 = f64::from_bits(0x3FEFFFFFFFFFFFFF);

    Ok(coords
        .iter()
        .zip(bpa.iter())
        .map(|(&val, &bits)| {
            if bits == 0 {
                0.0
            } else {
                (val as f64 / 2f64.powi(bits as i32)).min(JUST_UNDER_ONE)
            }
        })
        .collect())
}

/// Returns the number of significant bits each axis receives for a given
/// dimension count.
///
/// The first `256 % n` axes get `⌊256/n⌋ + 1` bits; the rest get `⌊256/n⌋`.
///
/// # Errors
/// Returns [`FoldError::InvalidDimensions`] if `dimensions` is < 2 or > 256.
pub fn bits_per_axis(dimensions: usize) -> Result<Vec<u16>> {
    validate_dimensions(dimensions)?;
    Ok(morton::compute_bits_per_axis(dimensions))
}

/// Validate that dimensions is in the allowed range 2..=256.
///
/// `dimensions == 1` is rejected because a single axis would need 256 bits,
/// which exceeds the `u128` coordinate type.
fn validate_dimensions(dimensions: usize) -> Result<()> {
    if dimensions < 2 || dimensions > 256 {
        return Err(FoldError::InvalidDimensions(dimensions));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ──────────────────────────────────────────────────────────────
    // Round-trip identity tests
    // ──────────────────────────────────────────────────────────────

    #[test]
    fn roundtrip_2d() {
        let name = XorName::from_content(b"roundtrip 2d");
        let coords = fold(&name, 2).unwrap();
        let recovered = unfold(&coords, 2).unwrap();
        assert_eq!(name, recovered);
    }

    #[test]
    fn roundtrip_3d() {
        let name = XorName::from_content(b"roundtrip 3d");
        let coords = fold(&name, 3).unwrap();
        let recovered = unfold(&coords, 3).unwrap();
        assert_eq!(name, recovered);
    }

    #[test]
    fn roundtrip_4d() {
        let name = XorName::from_content(b"roundtrip 4d");
        let coords = fold(&name, 4).unwrap();
        let recovered = unfold(&coords, 4).unwrap();
        assert_eq!(name, recovered);
    }

    #[test]
    fn roundtrip_8d() {
        let name = XorName::from_content(b"roundtrip 8d");
        let coords = fold(&name, 8).unwrap();
        let recovered = unfold(&coords, 8).unwrap();
        assert_eq!(name, recovered);
    }

    #[test]
    fn roundtrip_256d() {
        let name = XorName::from_content(b"roundtrip 256d");
        let coords = fold(&name, 256).unwrap();
        assert_eq!(coords.len(), 256);
        // Each coordinate should be 0 or 1
        assert!(coords.iter().all(|&c| c <= 1));
        let recovered = unfold(&coords, 256).unwrap();
        assert_eq!(name, recovered);
    }

    #[test]
    fn roundtrip_many_dimensions() {
        let name = XorName::from_content(b"multi-dim test");
        // Test a selection of dimension counts
        for n in [2, 3, 4, 5, 7, 8, 16, 32, 64, 128, 256] {
            let coords = fold(&name, n).unwrap();
            assert_eq!(coords.len(), n, "dim={n}");
            let recovered = unfold(&coords, n).unwrap();
            assert_eq!(name, recovered, "round-trip failed for dim={n}");
        }
    }

    // ──────────────────────────────────────────────────────────────
    // Determinism
    // ──────────────────────────────────────────────────────────────

    #[test]
    fn deterministic() {
        let name = XorName::from_content(b"determinism check");
        let first = fold(&name, 3).unwrap();
        for _ in 0..100 {
            assert_eq!(first, fold(&name, 3).unwrap());
        }
    }

    // ──────────────────────────────────────────────────────────────
    // Edge cases
    // ──────────────────────────────────────────────────────────────

    #[test]
    fn all_zeros() {
        let name = XorName([0u8; 32]);
        let coords = fold(&name, 4).unwrap();
        assert!(coords.iter().all(|&c| c == 0));
        let recovered = unfold(&coords, 4).unwrap();
        assert_eq!(name, recovered);
    }

    #[test]
    fn all_ones() {
        let name = XorName([0xFF; 32]);
        let coords = fold(&name, 4).unwrap();
        let bpa = bits_per_axis(4).unwrap();
        for (i, &c) in coords.iter().enumerate() {
            let expected = (1u128 << bpa[i] as u32) - 1;
            assert_eq!(c, expected, "axis {i}");
        }
        let recovered = unfold(&coords, 4).unwrap();
        assert_eq!(name, recovered);
    }

    // ──────────────────────────────────────────────────────────────
    // Error cases
    // ──────────────────────────────────────────────────────────────

    #[test]
    fn error_zero_dimensions() {
        let name = XorName([0u8; 32]);
        assert!(fold(&name, 0).is_err());
    }

    #[test]
    fn error_one_dimension() {
        let name = XorName([0u8; 32]);
        assert!(fold(&name, 1).is_err());
        assert!(unfold(&[0], 1).is_err());
        assert!(fold_normalised(&name, 1).is_err());
    }

    #[test]
    fn error_257_dimensions() {
        let name = XorName([0u8; 32]);
        assert!(fold(&name, 257).is_err());
    }

    #[test]
    fn error_coordinate_overflow() {
        // For 4 dimensions, each axis gets 64 bits.
        // A value that uses more than 64 bits should be rejected.
        let coords = vec![u128::MAX, 0, 0, 0];
        assert!(unfold(&coords, 4).is_err());
    }

    #[test]
    fn error_mismatched_coords_len() {
        let coords = vec![0u128, 1, 2]; // 3 coords
        assert!(unfold(&coords, 4).is_err()); // but claiming 4 dimensions
    }

    // ──────────────────────────────────────────────────────────────
    // Normalised output
    // ──────────────────────────────────────────────────────────────

    #[test]
    fn normalised_range() {
        let name = XorName::from_content(b"normalised test");
        let norm = fold_normalised(&name, 3).unwrap();
        assert_eq!(norm.len(), 3);
        for &v in &norm {
            assert!((0.0..1.0).contains(&v), "value {v} not in [0, 1)");
        }
    }

    #[test]
    fn normalised_all_ones_stays_below_one() {
        let name = XorName([0xFF; 32]);
        // For dimensions 2-4, each axis has ≥ 64 bits (above f64 precision).
        // The maximum coordinate (2^bits - 1) must NOT round up to 1.0.
        for dim in [2, 3, 4] {
            let norm = fold_normalised(&name, dim).unwrap();
            for (axis, &v) in norm.iter().enumerate() {
                assert!(v < 1.0, "dim={dim} axis={axis}: value {v} must be < 1.0");
            }
        }
    }

    #[test]
    fn normalised_all_zeros() {
        let name = XorName([0u8; 32]);
        let norm = fold_normalised(&name, 4).unwrap();
        assert!(norm.iter().all(|&v| v == 0.0));
    }

    // ──────────────────────────────────────────────────────────────
    // bits_per_axis
    // ──────────────────────────────────────────────────────────────

    #[test]
    fn bits_per_axis_sum() {
        for n in 2..=256 {
            let bpa = bits_per_axis(n).unwrap();
            assert_eq!(bpa.len(), n);
            let total: usize = bpa.iter().map(|&b| b as usize).sum();
            assert_eq!(total, 256, "total bits should be 256 for n={n}");
        }
    }

    #[test]
    fn bits_per_axis_error() {
        assert!(bits_per_axis(0).is_err());
        assert!(bits_per_axis(1).is_err());
        assert!(bits_per_axis(257).is_err());
    }
}
