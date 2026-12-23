# Attribution

## Methodology
CircuitCraft's engineering process (layered pure-Rust core, command-based
engine, replaceable egui + wgpu UI, WebAssembly build, built-in MCP server,
agent-driven development with skill files and xtask gates) follows the
methodology of the SolidCraft project. No SolidCraft code is copied.

## Reference tools (black box only)
| Tool | Licence | How it is used |
|------|---------|----------------|
| ngspice 42 | Modified BSD | Executed as a black box by `scripts/regen-spice-goldens.sh` to produce reference numbers in `crates/spice-core/tests/golden/*.ngspice.txt`. No source code read or copied. |

## Public formats and standards implemented from their specifications
* Berkeley SPICE netlist syntax (subset) — `crates/spice-core/src/netlist.rs`
* Intel HEX — `crates/mcu-vsm/src/hex.rs`
* Gerber RS-274X — `crates/pcb-geom/src/export.rs`
* JSON-RPC 2.0 and the Model Context Protocol — `crates/mcp`
* PDF (ISO 32000-1:2008, the PDF 1.7 specification Adobe publishes free of
  charge; PDF 1.4 subset with the standard Type 1 fonts, no embedded font
  files) — `crates/engine/src/pdf.rs`. The advance widths of the eight
  glyphs used to compose Ğ ğ İ Ş ş come from Adobe's published metrics for
  the standard fonts.
* CSV (RFC 4180) — `crates/engine/src/bom.rs`
* ISO 216 sheet sizes and ISO 5457 / ISO 7200 style frames and title blocks
  (dimensions only) — `crates/engine/src/layout.rs`

## Textbook algorithms
Modified Nodal Analysis, companion models for trapezoidal / backward-Euler
integration, Gaussian elimination with partial pivoting and union-find are
standard textbook material, implemented from first principles.

## Dependencies
See `THIRD-PARTY-LICENSES.txt` (generated and checked by
`cargo xtask licences --check`).
