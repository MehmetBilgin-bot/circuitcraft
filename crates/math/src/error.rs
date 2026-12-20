use thiserror::Error;

/// Errors produced by the math layer. Every failure is reported, never panicked.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum MathError {
    #[error("matrix is singular or ill-conditioned at column {column}")]
    Singular { column: usize },
    #[error("dimension mismatch: expected {expected}, got {got}")]
    DimensionMismatch { expected: usize, got: usize },
    #[error("index ({row}, {col}) is outside a {size}x{size} matrix")]
    OutOfBounds { row: usize, col: usize, size: usize },
    #[error("non-finite value encountered: {0}")]
    NonFinite(&'static str),
    #[error("cannot parse engineering value {input:?}: {reason}")]
    Parse { input: String, reason: &'static str },
}
