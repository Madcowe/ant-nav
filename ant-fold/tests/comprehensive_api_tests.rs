use ant_fold::{bits_per_axis, fold, fold_normalised, unfold, FoldError};
use rand::{thread_rng, Rng};
use xor_name::XorName;

/// Helper to generate a random `XorName`.
fn random_xorname() -> XorName {
    let mut rng = thread_rng();
    let mut bytes = [0u8; 32];
    rng.fill(&mut bytes);
    XorName(bytes)
}

#[test]
fn test_comprehensive_random_roundtrips() {
    // Generate 100 random XorNames and test them across ALL valid dimensions from 2 to 256.
    // Dimension 1 is rejected: 256 bits cannot fit in a single u128.
    let names: Vec<XorName> = (0..100).map(|_| random_xorname()).collect();

    for name in &names {
        for dim in 2..=256 {
            let coords = fold(name, dim).expect("Folding failed");
            assert_eq!(coords.len(), dim, "Expected {} coordinates, got {}", dim, coords.len());
            
            let recovered = unfold(&coords, dim).expect("Unfolding failed");
            assert_eq!(
                *name, recovered,
                "Roundtrip failed for dimension {} with name {:?}",
                dim, name
            );
        }
    }
}

#[test]
fn test_comprehensive_normalised_bounds() {
    // Generate 1,000 random XorNames and ensure they all produce coordinates in [0.0, 1.0)
    let names: Vec<XorName> = (0..1000).map(|_| random_xorname()).collect();

    for name in &names {
        // Test a few select dimensions to save time, including extremes
        for dim in [2, 3, 7, 16, 64, 127, 256] {
            let coords = fold_normalised(name, dim).expect("Normalised folding failed");
            assert_eq!(coords.len(), dim);
            
            for (axis, &val) in coords.iter().enumerate() {
                assert!(
                    (0.0..1.0).contains(&val),
                    "Coordinate value {} out of bounds for dim {}, axis {}",
                    val, dim, axis
                );
            }
        }
    }
}

#[test]
fn test_comprehensive_error_handling() {
    let name = random_xorname();

    // Invalid dimension 0
    assert!(matches!(fold(&name, 0), Err(FoldError::InvalidDimensions(0))));
    assert!(matches!(unfold(&[], 0), Err(FoldError::InvalidDimensions(0))));
    assert!(matches!(fold_normalised(&name, 0), Err(FoldError::InvalidDimensions(0))));
    assert!(matches!(bits_per_axis(0), Err(FoldError::InvalidDimensions(0))));
    // Invalid dimension 1 (256 bits cannot fit in u128)
    assert!(matches!(fold(&name, 1), Err(FoldError::InvalidDimensions(1))));
    assert!(matches!(unfold(&[0], 1), Err(FoldError::InvalidDimensions(1))));
    assert!(matches!(fold_normalised(&name, 1), Err(FoldError::InvalidDimensions(1))));
    assert!(matches!(bits_per_axis(1), Err(FoldError::InvalidDimensions(1))));

    // Invalid dimension > 256
    assert!(matches!(fold(&name, 257), Err(FoldError::InvalidDimensions(257))));
    assert!(matches!(unfold(&[], 257), Err(FoldError::InvalidDimensions(257))));
    assert!(matches!(fold_normalised(&name, 257), Err(FoldError::InvalidDimensions(257))));
    assert!(matches!(bits_per_axis(257), Err(FoldError::InvalidDimensions(257))));

    // Unfold with mismatched coords length
    let coords = vec![0u128; 3];
    assert!(matches!(unfold(&coords, 4), Err(FoldError::CoordinateLengthMismatch { expected: 4, got: 3 })));

    // Coordinate overflow
    for dim in 2..=256 {
        let bpa = bits_per_axis(dim).unwrap();
        let mut coords = vec![0u128; dim];
        
        // Find an axis that has fewer than 128 bits
        if let Some(axis) = bpa.iter().position(|&b| b < 128) {
            let max_bits = bpa[axis];
            // Set the coordinate to a value one larger than the max allowed
            coords[axis] = (1u128 << max_bits) + 1;
            
            let res = unfold(&coords, dim);
            assert!(
                matches!(res, Err(FoldError::CoordinateOverflow { axis: a, max_bits: b }) if a == axis && b == max_bits),
                "Expected CoordinateOverflow for axis {} max_bits {}, got {:?}", axis, max_bits, res
            );
        }
    }
}

#[test]
fn test_single_bit_patterns() {
    // Create 256 XorNames, each with exactly one bit set
    for bit in 0..256 {
        let mut bytes = [0u8; 32];
        let byte_idx = 31 - (bit / 8);
        let bit_within_byte = bit % 8;
        bytes[byte_idx] = 1 << bit_within_byte;
        
        let name = XorName(bytes);
        
        // Fold into 256 dimensions
        let coords = fold(&name, 256).unwrap();
        
        // Exactly one coordinate should be 1, the rest 0
        let sum: u128 = coords.iter().sum();
        assert_eq!(sum, 1, "Expected sum 1, got {} for bit {}", sum, bit);
        
        // The coordinate that is 1 should correspond to `bit % 256 == bit`
        assert_eq!(coords[bit], 1);
        
        let recovered = unfold(&coords, 256).unwrap();
        assert_eq!(name, recovered);
    }
}

#[test]
fn test_random_coordinate_overflows() {
    let mut rng = thread_rng();
    
    for _ in 0..100 {
        let dim = rng.gen_range(2..=256);
        let bpa = bits_per_axis(dim).unwrap();
        
        let mut coords = vec![0u128; dim];
        for i in 0..dim {
            if bpa[i] < 128 {
                // Generate a random valid coordinate
                coords[i] = rng.gen_range(0..=(1u128 << bpa[i]) - 1);
            } else {
                coords[i] = rng.gen::<u128>();
            }
        }
        
        // This should always succeed
        assert!(unfold(&coords, dim).is_ok());
        
        // Now corrupt a random axis (if it has < 128 bits limit)
        let candidate_axes: Vec<usize> = (0..dim).filter(|&i| bpa[i] < 128).collect();
        if !candidate_axes.is_empty() {
            let axis_to_corrupt = candidate_axes[rng.gen_range(0..candidate_axes.len())];
            let max_val = (1u128 << bpa[axis_to_corrupt]) - 1;
            
            // Add a random amount to guarantee overflow without wrapping around in u128
            // since bpa[axis_to_corrupt] < 128, u128::MAX is safe to avoid.
            let overflow_val = max_val + 1 + rng.gen_range(0..10000);
            coords[axis_to_corrupt] = overflow_val;
            
            let res = unfold(&coords, dim);
            assert!(
                matches!(res, Err(FoldError::CoordinateOverflow { axis: a, .. }) if a == axis_to_corrupt)
            );
        }
    }
}

#[test]
fn test_normalised_all_ones_never_reaches_one() {
    let name = XorName([0xFF; 32]);
    // For low dimensions each axis has ≥ 64 bits, exceeding f64 precision.
    // The maximum coordinate (2^bits - 1) must NOT round up to 1.0.
    for dim in [2, 3, 4, 5, 6, 7, 8] {
        let norm = fold_normalised(&name, dim).unwrap();
        for (axis, &val) in norm.iter().enumerate() {
            assert!(
                val < 1.0,
                "dim={dim} axis={axis}: value {val} must be < 1.0"
            );
        }
    }
}
