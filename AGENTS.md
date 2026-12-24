# CircuitCraft — agent rules (single source of truth)

CircuitCraft is an independent, open-source, pure-Rust PCB design and
mixed-signal / MCU circuit simulation tool. It runs on the desktop (Linux
Wayland/X11 + Vulkan first, then Windows and macOS) and in the browser
(`wasm32-unknown-unknown`), and exposes every action to AI agents through a
built-in MCP server.

Code, comments, commit messages and technical docs are written in English.

## 1. Non-negotiable rules

1. **Clean room.** Never run, automate, decompile or inspect commercial
   EDA/simulation software (Proteus or others). Never copy their files,
   libraries, icons, help text, file formats or internal behaviour. Command
   ids are our own (`schematic.place`, `sim.run_transient`, `pcb.route_trace`).
2. **Licence boundary.** Our code is `MIT OR Apache-2.0`. Do not copy *or read*
   GPL, LGPL or AGPL source code (e.g. Qucs, GPL-2.0). Permissively licensed
   tools (ngspice, Modified BSD; MIT/Apache Rust crates) may be *executed* as
   black boxes to produce reference values and golden outputs — nothing more.
   Every dependency is audited by `cargo xtask licences --check` against
   `THIRD-PARTY-LICENSES.txt`.
3. **Never crash.** No `unwrap()`, `expect()`, `panic!()`, `todo!()`,
   `unreachable!()` or slice indexing (`a[i]`) outside tests — enforced by
   workspace clippy lints (`clippy.toml` exempts tests). `unsafe` is forbidden
   (`#![forbid(unsafe_code)]` in every crate root + workspace lint). Every
   unsupported case returns a descriptive `Err` starting with
   `"not yet supported: ..."`. All input (files, JSON, netlists, MCP messages)
   is hostile: bound sizes, validate values, never trust indices. Every crash
   fix ships with a regression test.
4. **No global state, deterministic.** No statics with interior mutability,
   no thread-locals in the core. Simulations are pure functions of their
   inputs; one isolated instance per thread; same circuit + same seed ⇒
   bit-identical results (tested in `spice-core`).
5. **Every action is a command.** Every schematic, simulation or PCB action
   is an `engine` command with named parameters and JSON input/output
   schemas. Toolbar, dialogs, CLI, scripts/plugins and MCP all call the same
   commands. Programmatic calls never open UI.
6. **Truth comes from exact data.** Netlists, ERC/DRC verdicts, distance and
   contact checks and simulation timing come from the exact mathematical /
   fixed-point geometric model. Meshes and rasters are display-only.
7. **Targets.** Pure Rust; builds for desktop and `wasm32-unknown-unknown`
   (checked by `cargo xtask wasm`).
8. **No Claude/Anthropic brand colours.** Nowhere in the program (light and
   dark themes, icons, plots, PNG/SVG output, the web page, screenshots):
   no orange, terracotta, tan or warm cream/beige tones. Use the palettes in
   `crates/ui-egui/src/theme.rs` (cool neutrals, blue selection, violet net
   labels). `cargo xtask colours` checks every colour literal; never bypass
   it (maintainer's rule, D36).

## 2. Crate layers (enforced by `cargo xtask layers`)

| Layer | Crate | May depend on |
|------:|-------|---------------|
| 0 | `crates/math` — units, fixed-point `Nm`, linear algebra, 2D geometry | — |
| 0 | `crates/i18n` — UI message catalogs (`en`, `tr`), no dependencies | — |
| 1 | `crates/spice-core` — MNA `.op/.dc/.tran/.ac` | math |
| 1 | `crates/mcu-vsm` — `ClockedDevice`, `PinBus`, analog/digital bridge, AVR (ATmega328P), Cortex-M3 (STM32F103) | — |
| 1 | `crates/pcb-geom` — symbols, footprints, traces, pours, stackup, DRC/ERC, Gerber | math |
| 2 | `crates/doc` — document model, nets, history (no commands, no UI) | math, pcb-geom |
| 3 | `crates/engine` — command registry, schemas, undo/redo, headless capture | layers 0–2 |
| 4 | `crates/mcp` — JSON-RPC 2.0 MCP server | engine |
| 5 | `crates/ui-egui` — egui + wgpu UI, theme tokens, code-drawn icons | engine, mcp, pcb-geom, doc (read-only model), math, i18n |
| 6 | `apps/circuitcraft`, `apps/circuitcraft-web` | ui-egui |
| 6 | `apps/circuitcraft-cli` | engine, mcp |

Nothing below `ui-egui` may depend — even transitively — on `egui`,
`eframe`, `wgpu`, `winit` or `epaint`. Every crate opts into workspace lints.

## 3. Automation gates

| Command | Checks |
|---------|--------|
| `cargo xtask ci` | everything below + `fmt --check`, `clippy --all-targets -D warnings`, `test --workspace` |
| `cargo xtask layers` | layer table, transitive UI ban, lint opt-in, `forbid(unsafe_code)` |
| `cargo xtask licences [--check]` | SPDX policy; regenerate / verify `THIRD-PARTY-LICENSES.txt` |
| `cargo xtask assets` | no bundled image/font/icon files in crates (icons are drawn in code) |
| `cargo xtask colours` | no Claude/Anthropic brand-like colour literal (orange/tan hues, warm neutrals, brand tones) in crates or apps |
| `cargo xtask messages` | every explanation the core crates can give has a translation in `crates/i18n/locales/errors.*.txt`, and none is left over |
| `cargo xtask wasm` | `cargo check --target wasm32-unknown-unknown` for core, UI and web app |
| `cargo xtask skills` | `.agents/skills/*/SKILL.md` front matter; `skills/*.md` served over MCP |

Run `cargo xtask ci` before declaring any task done, and paste its summary
in your hand-off note.

## 4. Task routing

| If you are working on… | Read first | Then update |
|------------------------|-----------|-------------|
| anything | `.agents/skills/circuitcraft-ground-rules/SKILL.md` | `plan/STATUS.md` |
| adding/moving a crate or dependency | `.agents/skills/circuitcraft-layers/SKILL.md` | xtask layer table, `cargo xtask licences` |
| a new user action | `.agents/skills/circuitcraft-commands/SKILL.md` | `skills/commands.md` if conventions change |
| solver features / accuracy | `.agents/skills/circuitcraft-spice-goldens/SKILL.md` | `plan/units/spice-core.md` |
| MCU models, digital ↔ analog | `.agents/skills/circuitcraft-mcu-vsm/SKILL.md` | `plan/units/mcu-vsm.md` |
| PCB, DRC/ERC, Gerber | `plan/units/pcb-geom.md` | same |
| MCP tools / agent workflows | `skills/*.md`, `crates/mcp/src/tools.rs` | `plan/units/mcp.md` |
| UI | `crates/ui-egui/src/theme.rs`, `icons.rs` | `plan/units/ui.md` |
| error messages of any crate | module docs of `crates/i18n/src/explain.rs` | `crates/i18n/locales/errors.*.txt` (`cargo xtask messages`) |
| UI text / translations | `crates/i18n/locales/*.txt` | every locale file, `docs/tr/` if user-facing steps change |

## 5. Working conventions

* Small, reviewable commits; Conventional Commit prefixes
  (`feat(spice-core): …`, `fix(engine): …`, `test:`, `docs:`, `chore(xtask):`).
* Parallel agents take one `plan/units/*.md` unit each, claim it in
  `plan/STATUS.md`, and leave a hand-off note (what changed, gate output,
  open questions) when they stop.
* **Every user-visible UI string goes through `cc_i18n::Catalog`** (`self.t("key")`
  / `tf`). Add the key to *every* file in `crates/i18n/locales/`; tests fail on
  missing keys, missing `cmd.<id>` summaries and mismatched `{placeholders}`.
  Command ids, JSON field names and units stay English.
* **Error messages are written in English in the core** and stay English for
  CLI, scripts and MCP. The UI shows them through `Catalog::explain` (D61):
  after adding or changing one, run `cargo xtask messages` and add the pair it
  asks for to `crates/i18n/locales/errors.tr.txt`.
* Prefer returning `Result` with context over logging and continuing.
* New file formats are implemented from public specifications only; cite the
  specification in the module doc comment and in `ATTRIBUTION.md`.
