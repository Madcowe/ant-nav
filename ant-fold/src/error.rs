use thiserror::Error;

/// Errors that can occur during fold/unfold operations.
#[derive(Debug, Error)]
pub enum FoldError {
    /// The requested number of dimensions is outside the valid range 2..=256.
    #[error("dimensions must be between 2 and 256, got {0}")]
    InvalidDimensions(usize),

    /// The coordinate slice length doesn't match the dimension count.
    #[error("coordinate length mismatch: expected {expected}, got {got}")]
    CoordinateLengthMismatch {
        /// Expected number of coordinates (== dimensions).
        expected: usize,
        /// Actual length of the coordinate slice.
        got: usize,
    },

    /// A coordinate value exceeds the number of bits allocated for its axis.
    #[error("coordinate for axis {axis} exceeds its {max_bits}-bit budget")]
    CoordinateOverflow {
        /// Which axis (0-indexed) overflowed.
        axis: usize,
        /// Maximum number of bits permitted for this axis.
        max_bits: u16,
    },
}

/// Convenience type alias for fold/unfold results.
pub type Result<T> = std::result::Result<T, FoldError>;
