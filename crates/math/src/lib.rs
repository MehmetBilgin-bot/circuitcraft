//! Layer 0 of CircuitCraft: engineering units, linear-algebra helpers and
//! 2D geometry primitives. This crate has no knowledge of circuits, documents
//! or user interfaces.
#![forbid(unsafe_code)]

pub mod complex;
pub mod error;
pub mod geom;
pub mod linalg;
pub mod sparse;
pub mod units;

pub use error::MathError;
