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

## Textbook algorithms
Modified Nodal Analysis, companion models for trapezoidal / backward-Euler
integration, Gaussian elimination with partial pivoting and union-find are
standard textbook material, implemented from first principles.

## Dependencies
See `THIRD-PARTY-LICENSES.txt` (generated and checked by
`cargo xtask licences --check`).
