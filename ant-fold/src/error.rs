use thiserror::Error;

/// Errors that can occur during fold/unfold operations.
#[derive(Debug, Error)]
pub enum FoldError {
    /// The requested number of dimensions is outside the valid range 1..=256.
    #[error("dimensions must be between 1 and 256, got {0}")]
    InvalidDimensions(usize),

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
