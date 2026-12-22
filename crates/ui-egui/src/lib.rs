//! Layer 5: the replaceable egui + wgpu user interface.
//!
//! The UI owns no logic: every button issues an engine command through the
//! same registry the CLI and MCP server use. Nothing below this crate may
//! depend on egui or wgpu (enforced by `cargo xtask layers`).
#![forbid(unsafe_code)]

mod app;
pub mod editor;
pub mod icons;
pub mod library;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_file;
pub mod theme;
pub mod web_file;

pub use app::{CircuitCraftApp, detect_language};
pub use cc_i18n::Lang;
