//! Layer 1: exact geometry for schematics and boards.
//!
//! All checks (DRC, ERC) run on exact fixed-point geometry and explicit
//! connectivity, never on rendered meshes or rasters.
#![forbid(unsafe_code)]

pub mod board;
pub mod copper;
pub mod drc;
pub mod erc;
pub mod export;
pub mod font;
pub mod footprint;
pub mod ipc2581;
pub mod place;
pub mod pour;
pub mod ratsnest;
pub mod route;
pub mod stackup;
pub mod symbol;

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum GeomError {
    #[error("not yet supported: {0}")]
    Unsupported(String),
    #[error("invalid geometry: {0}")]
    Invalid(String),
    #[error(transparent)]
    Math(#[from] cc_math::MathError),
}

pub type Result<T> = std::result::Result<T, GeomError>;
