# Architecture decisions

Each entry: decision, why, and how to reverse it. Defaults chosen in round 2
are reversible; anything that changes the product's goal goes to the owner.

## D1. Scripting runtime for `run_script` and plugins — Rhai (proposed default)
* Why: pure Rust (MIT OR Apache-2.0), no `unsafe` needed in our code, builds
  for wasm32, sandboxable (operation/time limits), scripts call engine
  commands only, so the "every action is a command" rule holds.
* Alternatives kept open: WASM components (heavier tooling, best isolation)
  and Python via an external process (desktop only, not in the browser).
* Reverse: the runtime will sit behind one `run_script` entry point in the
  engine; swapping it touches one crate. Not implemented yet.

## D2. Linear solver — in-house, dense LU now, sparse LU next
* Why: keeps `forbid(unsafe_code)` meaningful across the stack, deterministic
  pivot order, wasm-friendly. Dense LU is fine up to a few hundred unknowns.
* Next: sparse LU with fill-reducing ordering (AMD from the published paper)
  behind the existing `SparseBuilder` API, which already collects triplets.
* Reverse: `SparseBuilder::solve` is the only call site; a permissive crate
  (e.g. faer) can replace it if performance demands.

## D3. Document format — JSON with `format_version` + migration chain
* Why: diff-friendly, agent-readable, trivially wasm-compatible.
* `cc_doc::migrate` upgrades old files one version at a time; each step is a
  pure JSON → JSON function with a test. Newer/unknown versions are rejected.
* New optional fields use `#[serde(default)]` and do not need a bump.

## D4. Web bundling — trunk
* Why: permissive (MIT/Apache), standard for eframe apps, one command
  (`trunk build --release` in `apps/circuitcraft-web`). `cargo xtask wasm`
  keeps type-checking without it. To be wired into CI with artefact upload.

## D5. GPU headless capture — separate `capture-wgpu` crate at the UI layer
* Why: `engine` must not depend on wgpu (layer rule). The crate implements
  `engine::capture::CaptureBackend` with an offscreen wgpu device (GPU first,
  then wgpu's software adapter) and is injected by apps; CPU raster remains
  the final fallback. Not implemented yet.

## D6. MCU cores — hand-written decoders from public ISA manuals
* Why: AVR and Thumb-2 encodings are public; a table-driven decoder written
  from the manuals keeps us clean-room and testable instruction by instruction.

## D7. Fonts — keep egui's default fonts (OFL-1.1 / Ubuntu Font Licence)
* Why: permissive font licences, allowed by `cargo xtask licences`.
* Reverse: ship our own OFL font set if the owner prefers; UI only.

## D8. Diode model scope (round 2)
* Shockley equation with IS and N, classic SPICE defaults (IS=1e-14, N=1),
  GMIN across the junction, junction-voltage limiting (Nagel 1975), gmin
  stepping then source stepping for the operating point. RS, CJO, TT, BV are
  "not yet supported" and rejected by the netlist parser.

## D9. UI translations — in-house `key = value` catalogs (round 3)
* Plain-text catalogs in `crates/i18n/locales/`, embedded with `include_str!`,
  owned by the app (`Catalog`, no global state), English then key fallback.
  No Fluent/gettext dependency: our needs are simple `{name}` placeholders and
  two languages; tests enforce key and placeholder parity.
* Language: `CIRCUITCRAFT_LANG`, `LC_ALL`, `LC_MESSAGES`, `LANG`, then the OS
  locale (`sys-locale`, MIT OR Apache-2.0) or the browser `navigator.language`;
  user can switch at runtime. Choice is not persisted yet.
* Engine error *details* stay English (they are also the MCP/agent contract);
  only the category is translated in the UI.
* Reverse: swap the catalog backend for Fluent if plural rules become needed.

## D10. Schematic editing UX (round 4)
* Mouse gestures map 1:1 to engine commands (`schematic.move_component`,
  `schematic.connect`, `schematic.disconnect`, `schematic.remove_component`,
  `schematic.set_value`), so every edit is undoable and scriptable.
* Wires stay pin-to-pin connections drawn as an L; the router picks the L
  that crosses fewer part bodies. No stored wire geometry yet (keeps the
  document format unchanged).
* The view auto-fits and is frozen while dragging; zoom/pan later.
* Files: a path prompt instead of a native dialog crate (avoids a large
  dependency tree and portal/GTK runtime needs); desktop only.
* Language and last file path are remembered with eframe's `persistence`
  feature (RON in the platform data dir / browser localStorage);
  `CIRCUITCRAFT_LANG` still wins.

## D11. Component rotation (round 5)
* `Component.rotation` ∈ {0, 90, 180, 270} (clockwise, y down), serde
  default 0 and omitted when 0, so v1 files stay valid without a format bump.
  `Component::place` is the single symbol→schematic transform used by the
  UI, hit testing and headless capture. Mirroring is not modelled yet.

## D12. Teaching examples and device currents (round 6)
* Examples live in `engine::examples` (not `spice-core`) because they are
  documents with layout; each carries a suggested analysis so every client
  can "open and run" it. They mirror the ngspice golden netlists and the
  engine test compares them to those goldens (0.2 % of peak).
* `.op`/`.dc` results now also report resistor and diode currents (terminal
  1 → 2, i.e. anode → cathode), computed from node voltages; sources keep the
  SPICE sign. Transient results still report source/inductor currents only.

## D13. Distribution without Rust (round 7)
* Web: trunk (D4) builds `apps/circuitcraft-web`; GitHub Pages deploys it from
  `main` via `actions/deploy-pages`. trunk is a pinned release binary in CI.
* Browser files use two new commands, `document.export` (JSON text out) and
  `document.import` (JSON text in, undoable, same validation as
  `document.open`), so the browser path stays inside the command model and
  needs no file system. The UI turns them into a download / file picker.
* Desktop: `.github/workflows/release.yml` builds unsigned zips (Linux x86_64,
  Windows x86_64, macOS arm64) on `v*` tags; each holds the app, CLI,
  licences, the Turkish guide and example scripts. Release Windows builds use
  the GUI subsystem (no console). Reverse: add signing/notarisation or
  installers (MSI/DMG) when a signing identity exists.

## D14. Transient device currents and beginner hints (round 8)
* `.tran` records resistor/diode currents from node voltages and capacitor
  currents from the companion-model state, so `i(c1)` matches what the
  integrator used. Verified against ngspice `@dev[i]` vectors
  (`* golden-currents:` / `* golden-itol:` in golden netlists). `.ac` device
  currents stay unsupported for now.
* Error details stay English (AGENTS.md); instead, recognised mistakes carry
  a stable `Diagnosis` id + subject (`EngineError::hint`, `hint` in JSON
  errors), translated in the UI as `hint.<id>`. A missing ground is now
  reported before simulation instead of as a singular matrix.
* `SpiceError::Singular { unknown }` replaces the formatted
  `InvalidCircuit` text for singular matrices (same message).

## D15. Shared links and the LED part (round 9)
* Links carry the whole document in the URL fragment
  (`#doc=<base64url(compact JSON)>`; ~2 KB for the examples), so nothing is
  uploaded and links work from the static GitHub Pages site. No compression
  yet (would need a new dependency); revisit if real designs outgrow URLs.
  `#example=<name>` gives short links to built-in examples.
* `led` is its own `ComponentKind` (prefix `LED`, own symbol and icon) that
  maps to the Shockley diode with a generic red-LED default
  (IS = 1e-18 A, N = 2 → ≈1.9 V at 10 mA; `engine::convert::LED_MODEL`).
  Checked against ngspice (`led_op.cir`). The schematic glow after `.op`
  is display-only (rule 6).

## D16. Professional track: controlled sources and SPICE interchange (round 10)
* The project now targets industry use as well as teaching (see
  plan/ROADMAP.md).
* `ElementKind::{Vcvs, Vccs, Cccs, Ccvs}` use textbook MNA stamps. F/H name
  their controlling branch element, which is resolved through
  `Layout::ctrl_branch` and checked by `Circuit::check_references` before
  every analysis.
* The op-amp part is a finite-gain VCVS (default 1e5) from the output to
  ground. That is enough for linear negative-feedback circuits. GBW, swing and
  slew are on the roadmap.
* SPICE export writes the *simulated* circuit (`to_circuit`), so the deck
  matches the simulation exactly.
  * Numbers use `{:e}`, which is exact and unambiguous: SPICE reads `M` as
    milli, so SI suffixes are avoided.
  * Card names get a type letter when needed (`LED1` → `dled1`, `U1` → `eu1`).
* SPICE import places parts on an 8-wide grid. Connectivity is exact and
  layout is only for editing.
  * F/H have no schematic part yet, so importing them returns
    "not yet supported".
  * File extensions select the format in `document.save` / `document.open`.

## D17. Part library and placement tool (round 11)
* Parts are placed the way schematic editors generally work: pick a part
  from a categorised, searchable library, a ghost follows the pointer on the
  grid, a click places it, `R` rotates the ghost, `Esc` or a right click ends
  the tool. The tool stays armed after a click so several copies can be
  placed in a row. `P` focuses the search box; arrow keys and Enter pick from
  the keyboard.
* This follows common EDA conventions only (clean-room rule 1): layout,
  wording, icons, categories and shortcuts are our own and nothing is taken
  from any commercial tool's UI, libraries or files.
* The catalogue (`ui-egui/src/library.rs`) is a list of presets for
  `schematic.add_component`. Placing is one command with `x`, `y` and the new
  optional `rotation`, so undo, scripts and MCP see a single action. The
  catalogue is UI data, not a component model; new device kinds still start
  in `doc`/`spice-core`.
* The schematic view is frozen while the tool is armed, so auto-fit does not
  move the drawing after each click. `Fit` or loading a document unfreezes it.
* Reversal: the toolbar keeps quick buttons for the most common parts; the
  catalogue can later move to a data file or `engine` command if agents need
  to list presets.

## D18. Error-controlled time step and sparse LU (round 12)
* `.tran` keeps every `tstep` grid point and source breakpoint as a target
  and adds internal steps where error estimates ask for them; `tstep` is
  also the largest step (ngspice's default `tmax` is similar). Estimates come
  from divided differences over the last points:
  * capacitor voltages and inductor currents: textbook local truncation
    error of the rule, h³/12·|x‴| (trapezoidal) or h²/2·|x″| (backward Euler);
  * node voltages: straight-line interpolation error h²/8·|x″|, so plots,
    cursor readouts and measurements stay right where a diode switches
    between two grid points.
  Tolerance is `reltol·max(|x|) + abstol` (reltol default 1e-3, as SPICE;
  1e-6 V, 1e-9 A). A rejected step retries with the estimated ideal size
  (×0.9, between ⅛ and 0.9 of the step); after a breakpoint the history
  restarts and the first step is 1 % of the next interval. All plain f64
  arithmetic in a fixed order: still bit-identical across runs and threads.
* Effect: on the existing goldens 1–4 % more points and 7–50× smaller error;
  with `tstep` twice the RC time constant the old fixed step was off by
  0.63 V, now 3 mV (5 V swing), and 0.06 mV with `reltol=1e-5`.
* `reltol` is a `TranSpec` field, a `sim.run_tran` parameter and the only
  supported `.options` key (other keys are rejected as not yet supported).
* Linear solves: dense LU up to 100 unknowns (fastest there, and identical
  results to earlier rounds), sparse LU above. The sparse LU is right-looking
  elimination with Markowitz pivot choice and threshold partial pivoting
  (u = 0.1), from the textbook descriptions (Markowitz 1957; Duff, Erisman,
  Reid 1986). About 8× faster than dense at 2 000 unknowns, 10 000 in 0.3 s.
* Reversal / next: reuse the pivot order across Newton iterations and time
  steps (numeric refactor only) once large-circuit speed matters more.

## D19. Initial conditions: `IC=`, `.ic` and `uic` (round 13)
* Semantics follow the usual SPICE convention, checked against ngspice as a
  black box (four goldens):
  * without `uic` the transient starts from the operating point. `.ic`
    nodes are held at their value while it is solved (a 1 MS conductance to
    the value, the textbook "hold" method) and released at t = 0. Element
    `IC=` is ignored.
  * with `uic` there is no operating point. A capacitor starts at its `IC=`
    voltage, else at the difference of its nodes' `.ic` values (an unset node
    counts as 0 V), else at 0 V; an inductor at its `IC=` current, else 0 A.
* The t = 0 solution under `uic` comes from one backward-Euler step of
  1e-7·`tstep`, in which capacitors act as stiff voltage sources and
  inductors as stiff current sources. That makes node voltages and the
  capacitor currents the trapezoidal rule needs consistent with the given
  state (they move by less than 1e-7 relative). `.ic` values double as the
  Newton starting point, which helps diode circuits.
* In the document, `ic` is a numeric parameter of capacitors (V) and
  inductors (A); `sim.run_tran` takes `uic` (bool) and `ic` (net → volts).
  The UI has a UIC checkbox in the simulation bar and an inspector field for
  `ic`. Net `.ic` values live only in the command parameters: when a deck
  with `uic` is imported they are folded into the `ic` of capacitors that
  have no `IC=`, so the document reproduces the deck on its own.
* Reversal / next: store net initial conditions in the document (as a net
  property) if the UI needs them without `uic`; `.nodeset` (a starting guess
  without holding) is not supported yet.

## D20. Professional window chrome and drawing sheet (round 14)
* Goal: the look of a professional desktop EDA tool. The design is our own,
  built from general desktop and technical-drawing conventions; no other
  program's layout, colours, icons or artwork are copied (rule 1).
* Two palettes in `theme.rs`, every colour a named token: **light** (neutral
  grey chrome, an off-white "paper" sheet on a grey desk; the default) and
  **dark** (graphite). A unit test checks WCAG contrast for text (≥ 7:1),
  dimmed text, wires, labels and the frame (≥ 4.5:1) and traces (≥ 3:1). The
  palette is installed for both egui theme slots so the OS or browser
  light/dark setting cannot replace it; the choice is stored with the app
  settings.
* Layout: menu bar (File, Edit, View, Place, Simulation, Help) with the usual
  shortcuts (Ctrl+N/O/S, Ctrl+Z, Ctrl+Y / Ctrl+Shift+Z, F5 transient, Home
  fit), a flat grouped icon toolbar, part library and project tree on the
  left, properties and the MCP panel on the right, an output panel with the
  command console at the bottom, and a status bar (hint, cursor X/Y and sheet
  zone, grid, zoom, selection, revision, MCP state). Menus and toolbar call
  the same engine commands as before (rule 5).
* The schematic is drawn on a sheet with a border, zone numbers and letters
  (I and O skipped) and a title block, in the style of ISO 5457 / ISO 7200
  drawings. Sheet sizes are ISO 216 A4…A0 landscape; the sheet grows to the
  smallest size that holds the parts, anchored at grid (−20, −20) and moved
  in 20-unit steps so it does not jump while editing. The sheet is display
  only: it is not stored in the document and never affects netlists or
  simulation (rule 6).
* Plots: white plot area, round-value ticks (1-2-5 steps), a legend box and
  the zero line emphasised. Headless captures (`capture.rs`) use the light
  palette.
* egui's built-in fonts are kept. Loading system fonts was rejected for now
  because malformed font data can make the font loader panic (rule 3).
* Reversal / next: sheet size and title-block fields as document properties
  (and printing/PDF from the sheet), a dark option for captures, a validated
  system UI font, user-adjustable panel layout.

## D21. Temperature (round 15)
* One circuit temperature (SPICE `.temp`, default 27 °C) and one nominal
  temperature at which device parameters are given (SPICE `tnom`, default
  27 °C), both stored on `Circuit` and accepted in -200..=600 °C (outside it
  the junction equations under- or overflow).
* Every analysis first evaluates the circuit at its temperature
  (`Circuit::at_temperature`, idempotent): resistors
  `R·(1 + TC1·ΔT + TC2·ΔT²)` and diodes with the textbook SPICE law
  `IS(T) = IS·exp((T/Tnom − 1)·EG/(N·Vt))·(T/Tnom)^(XTI/N)` (XTI default 3,
  EG 1.11 eV); the junction thermal voltage kT/q uses the circuit
  temperature. At T = Tnom every value is exactly unchanged. Checked against
  ngspice as a black box: four goldens (resistor TC at 85 °C, three diode
  models at 125 °C with tnom 25, a -40..125 °C `.dc temp` sweep, a rectifier
  transient at 100 °C); diode voltages agree to about 5e-7 relative (the
  k/q constants differ in the 7th digit).
* `.dc temp start stop step` sweeps the temperature (`sim.run_dc` source
  `"temp"`); one layout serves every point because only values change.
* The diode exponential is now continued linearly above a current
  (1e20 A) instead of above a fixed exponent (80): a cold junction's tiny
  `IS` needs exponents above 80 for ordinary currents. Results for normal
  `IS` are unchanged.
* In the document the temperature is an analysis parameter (`temp` on all
  four `sim.run_*` commands, a toolbar field in the UI, `--temp` in the CLI),
  like `tstop` or `uic`, not a document property. Resistors gain `tc1`/`tc2`
  and diodes/LEDs `xti`/`eg` parameters, all at 27 °C. SPICE import rebases a
  deck's `tnom` to 27 °C exactly (`Circuit::with_nominal_temperature`: IS at
  the new reference, the TC quadratic re-expanded), and a deck's `.temp`
  travels with its suggested analysis.
* The current-source symbol's arrow now points at pin 2: positive current
  flows through the source from pin 1 (n+) to pin 2 (n-), as in SPICE. It
  pointed the other way before, while the simulation was already right.
* Reversal / next: per-instance `temp`/`dtemp`, temperature dependence of
  capacitors and of the coming diode CJO/VJ/BV and transistor models, the
  temperature as a stored document setting if projects need it.

## D22. Reuse of the sparse pivot order (round 16)
* Within one analysis the MNA matrix keeps its sparsity pattern; only values
  change between Newton iterations, time steps, sweep points and AC
  frequencies. The first sparse factorisation (Markowitz + threshold
  pivoting, D18) fixes the pivot order and the fill pattern; later matrices
  are refactored numerically with that order (`SparseLu::refactor`, row by
  row with a dense work vector: the numeric phase of the usual symbolic /
  numeric split, Duff, Erisman, Reid ch. 10).
* Safety: a refactorisation is refused, and the matrix pivoted afresh, when
  it has an entry outside the stored pattern, a different size, a
  non-finite multiplier, or a pivot below 1e-3 of the largest entry of its
  reduced row (a growth guard looser than the 0.1 threshold used when
  choosing pivots, since fill no longer matters). With the same pivots the
  refactorisation is bit-identical to a fresh factorisation.
* The cache (`LuCache`) belongs to one analysis run (it lives in the
  analysis layout), so results depend only on the sequence of matrices of
  that run: deterministic, and identical across threads. Systems up to 100
  unknowns keep the dense path and are unchanged bit for bit.
* Effect: a 6 000-unknown RC ladder transient with diodes runs about 5x
  faster (2.4-2.6 s to 0.5 s; 2 000 unknowns 0.75 s to 0.14 s); a
  refactorisation costs about a quarter of a fresh one.
* Reversal / next: a fully static pattern with precomputed update indices,
  or supernodal / BTF ordering, if larger circuits need more speed.

## D23. Diode series resistance and junction charge (round 17)
* Parameters follow the classic SPICE junction diode: `RS`, `CJO` (also
  `CJ0`/`CJ`), `VJ` (`PB`), `M` (`MJ`), `FC`, `TT`, with the SPICE defaults
  (0, 0, 1 V, 0.5, 0.5, 0), so existing designs are unchanged bit for bit.
* `RS` is split off before every analysis (`Circuit::for_analysis`) into a
  resistor `d1:rs` to an internal node `d1:a`. User names cannot contain
  `:`, so these never collide, and results leave them out. New elements are
  appended, so element indices (state, branch currents) stay stable.
* Charge: depletion `Q = CJO·VJ/(1−M)·(1 − (1 − V/VJ)^(1−M))` below
  `FC·VJ` and its quadratic extension above (continuous value and slope),
  plus diffusion `TT·Id` (Nagel's SPICE2 thesis; Antognetti & Massobrio,
  ch. 1). Transient uses the nonlinear-capacitor companion of the active
  rule (backward Euler / trapezoidal) on the charge, and the junction
  voltage of charge-storing diodes is under truncation-error step control.
  AC stamps `gd + jωC(Vop)`. The op point starts with the charge of its
  bias (no charging current); `uic` starts junctions at their terminals'
  `.ic` values, like a capacitor without its own IC.
* Temperature: `VJ(T) = VJ·T/Tnom − 3Vt·ln(T/Tnom) − Eg(Tnom)·T/Tnom + Eg(T)`
  with the silicon gap fit `Eg(T) = 1.16 − 7.02e-4·T²/(T+1108)`, and
  `CJO(T) = CJO·(1 + M·(4e-4·ΔT − ΔVJ/VJ))`. Moving `tnom` (SPICE import)
  is exact for IS and VJ and first-order for CJO, whose law is linear.
* Verification: ngspice goldens for an RS-dominated DC sweep, CJO/TT AC at
  27 °C and 100 °C (both within 1e-8 V), and a reverse-recovery transient
  against a 0.05 ns reference (ngspice's own 1 ns run is ~5 ps late at the
  snap-off; ours is within 0.5 ps).
* UI: the stop-time field is entered in seconds with SI prefixes (`150n`,
  `5m`) instead of milliseconds, since recovery happens in nanoseconds.
* Reversal / next: breakdown `BV`/`IBV` (zener) next round; sidewall
  capacitance, `AREA`, `TRS`, recombination current only if goldens or users
  need them.

## D24. Reverse breakdown and the zener part (round 18)
* `BV` (optional; none by default) and `IBV` (default 1 mA). Breakdown adds
  a mirrored exponential `-IS·exp(-(vd + knee)/(N·Vt))` with
  `knee = BV - N·Vt·ln(IBV/IS)`, so the breakdown current is exactly `IBV`
  at `vd = -BV`. The term is smooth (no region switch), uses the same
  emission coefficient `N` and follows `IS(T)`; `BV` itself does not move
  with temperature (no `TCV` yet). A knee at or below 0 V (BV too small for
  IBV/IS) is an error, since the diode would conduct at zero bias.
  Black-box ngspice runs agreed with this form to 6 digits, including the
  N ≠ 1 slope and the diffusion charge `TT·Id` counting breakdown current.
* Newton: in reverse the reflected voltage `-(vd + knee)` is limited with
  the same logarithmic damping as the forward junction, so a regulator
  converges from a zero start even at 1 kV.
* Zener part (`kind: "zener"`, designator `D`): a diode whose default model
  differs from the plain diode only in `bv = 5.1 V`, so a SPICE model
  imported as a zener (any diode with `BV`) converts back exactly. The
  symbol is the diode with a bent cathode bar. The inspector shows the
  defaults the simulation really uses (`cc_engine::default_param`; the LED
  fields used to show plain-diode values) and writes `bv = 0` as "none"
  for plain diodes.
* Examples carry a `view` hint (`voltages` / `currents`) in their
  suggested analysis so the UI opens the telling plot.
* Reversal / next: `TCV`, low-level breakdown (`IBVL`/`NBVL`), separate
  `NBV` if vendor models need them (currently "not yet supported").

## D25. Bipolar transistor: Gummel-Poon level 1 (round 19)
* `BjtModel` implements the SPICE2/3 Gummel-Poon equations from the
  published papers and textbooks (cited in `bjt.rs`): transport current
  `(If − Ir)/qb` with Early voltages `VAF`/`VAR` and high-injection knees
  `IKF`/`IKR`, B-E/B-C leakage `ISE/NE`, `ISC/NC`, depletion charges
  (`CJE/VJE/MJE`, `CJC/VJC/MJC`, `FC`) and transit-time charges
  `TF·If/qb`, `TR·Ir`; temperature laws for `IS` (`XTI`, `EG`), the betas
  (`XTB`), the leakage currents and the junction potentials/capacitances.
  A PNP is the NPN evaluated with all voltages and currents negated.
  The q1 (Early) denominator is floored at 1e-3 so hostile biases never
  divide by zero.
* `RB`/`RC`/`RE` are hidden internal nodes `q1:b`, `q1:c`, `q1:e` (same
  mechanism as the diode `RS`, now a shared `split_off` helper). Not yet:
  `IRB`/`RBM` (current-dependent base resistance), `XTF`/`VTF`/`ITF`/`PTF`,
  substrate (`CJS`), area factor, `XCJC` ≠ 1 — each "not yet supported".
* SPICE convention kept: 0 for `VAF`/`VAR`/`IKF`/`IKR` means infinite, in
  netlists and in the document.
* Newton: both junctions are limited with the diode's logarithmic damping.
  LTE control covers both junction charges.
* Results: terminal currents `ic(q1)`, `ib(q1)`, `ie(q1)` (positive into
  the terminal, including charge currents in transients), in `.op`, `.dc`
  and `.tran`. Goldens: `* golden-currents: q1` asks ngspice for
  `@q1[ic]`/`@q1[ib]`; `* golden-irel:` adds a relative current allowance
  because ngspice's rounded k/q constants shift exponential currents by
  ~1e-6 relative.
* Parts `npn`/`pnp` (designator `Q`): pins named `C`, `B`, `E` instead of
  numbers, because transistor pin numbering depends on the package
  (TO-92 EBC vs CBE) and belongs to the footprint, not the symbol. Default
  models are generic small-signal teaching values (not a vendor part).
  SPICE import stores only the parameters that differ from the part
  default. The inspector shows nine common parameters and the rest behind
  "Show all model parameters".
* `SymShape::Fill` (solid convex polygon) added for the emitter arrow; the
  headless capture rasterises it too.
* Bug fixed on the way: a DC sweep whose `(stop−start)/step` rounds just
  below an integer dropped its stop point.
* Reversal / next: MOSFET level 1/3 (next round), then `.subckt` so vendor
  transistor models can be used as-is.

## D26. MOSFET: SPICE level 1 (round 20)
* `MosModel` implements Shichman-Hodges from the published papers and
  textbooks (cited in `mosfet.rs`): square-law channel with body effect
  (`GAMMA`, `PHI`; a smooth `√PHI/(1 + vbs/2PHI)` continuation for a
  forward-biased bulk), `LAMBDA` in both regions, `W/(L − 2·LD)`, `KP`
  defaulting to `U0·Cox` when only `TOX` is given. The device is
  symmetric (drain/source swap for `vds < 0`); p-channel negates every
  voltage and current. Temperature: `KP ∝ T^−1.5`, `PHI` and `VTO` follow
  the band gap, bulk `IS`/`PB`/`CJ` the junction laws (agrees with ngspice
  at 100 °C to 5e-7 relative).
* Hidden elements (as for the diode `RS` and BJT resistances): `RD`/`RS`,
  the bulk junctions as diodes `m1:dbd`/`m1:dbs` (`IS`, `CBD`/`CBS` or
  `CJ`·`AD`/`AS`, `PB`, `MJ`, `FC`), the overlap capacitances
  `CGSO·W`, `CGDO·W`, `CGBO·Leff` as capacitors. The channel and the Meyer
  gate capacitances stay in the device; Meyer capacitances are averaged
  over each step (not charge-conserving, like classic SPICE), using a
  third reactive-state pair (`v3`, `i3`).
* Meyer details settled by black-box ngspice runs: the cgs/cgd split
  uses a saturation voltage of at least 25 mV (continuous in `vds` near
  threshold), and the subthreshold ramp scales the at-threshold values.
  `Cox` uses the CODATA vacuum permittivity (ngspice differs by ~3e-6
  relative; AC goldens allow it).
* Newton: each channel voltage moves at most `0.5 V + half its previous
  magnitude` per iteration; the bulk junctions use the diode limiting.
* `id(m1)` = channel plus drain-bulk junction conduction current, into
  the drain (equals ngspice's `@m[id]` for n-channel; ngspice reports
  p-channel drain current with the opposite sign, so PMOS goldens check
  the load current instead).
* Parts `nmos`/`pmos` (designator `M`): pins `D`, `G`, `S`, bulk tied to
  the source like a discrete device; defaults are a generic ~1 µm process
  (NMOS VTO 0.8 V KP 100 µA/V² W 10 µm; PMOS VTO −0.8 V KP 40 µA/V²
  W 25 µm; L 1 µm, TOX 20 nm), so a CMOS inverter switches near VDD/2.
  Importing a deck whose bulk is not the source is "not yet supported".
* Not yet: `CJSW`/`MJSW` sidewall, `NSUB`/`NSS`/`TPG` process
  parameters, `JS`, `RSH`, levels 2/3/BSIM, a 4-terminal part.
* Reversal / next: `.subckt` (vendor models), then a 4-terminal MOSFET
  part and level 3.

## D27. Subcircuits: flattened hierarchy and schematic blocks (round 21)
* The netlist reader splits `.subckt name ports … .ends [name]` blocks out
  of the deck and expands every `X` instance in place (flattening): the
  solver only ever sees a flat `Circuit`. Names follow the ngspice
  convention so goldens compare by name: nodes inside `x1` are `x1.mid`,
  devices `x1.r1` (ngspice prints `r.x1.r1`; the golden script maps it),
  nested instances `x1.x2.r1`. Ports bind to the caller's nodes; ground
  (`0`/`gnd`) is global and may not be a port. Hidden internal nodes keep
  their `:` names and stay out of results.
* Scoping: a `.model` inside a definition is local to it and shadows a
  deck-level model of the same name; other definitions are global (a
  definition may use one written later in the file).
* Limits for hostile input: depth 32, 256 ports, a duplicate definition
  or port, a definition that contains itself (directly or through
  others) and a total element budget (`MAX_ELEMENTS`, which stops
  exponential fan-out early) are errors. `PARAMS:`/`name=value` headers,
  a `.subckt` nested inside a definition, `.param`, `{expr}`, POLY/B
  sources and `.include`/`.lib` are "not yet supported".
* `Circuit` keeps a name → index map (rebuilt by `push`, skipped by serde,
  with a linear-scan fallback) so flattened decks with thousands of
  elements stay linear.
* Schematic: a `subcircuit` part (designator `X`) whose value names a
  definition stored in the document (`Schematic.subcircuits`: name →
  pins + full model text, ≤ 256 definitions, ≤ 1 MiB each). The model
  text is the user's; we ship no vendor models (licence boundary). Pins
  are the `.subckt` ports in order, drawn as a box with the first half
  on the left and the rest on the right (`symbol::block`, pin names
  inside, two grid units apart).
* `schematic.define_subcircuit` parses the text as a model library (only
  `.subckt`/`.model` cards), picks the one root definition (not used by
  another) unless `name` is given, checks the ports and test-expands it
  before storing. Redefining a used model must keep its pins (so wires
  stay valid); `set_value` may only switch a block to a model with the
  same pins; removing a used model is an error.
* Conversion expands each block through the stored text (parsed once per
  model). An unwired block pin becomes its own node `x1.<pin>` (an open
  end, like an unconnected pin of a real package) instead of an error.
* SPICE export is hierarchical: `X` cards plus each model text once
  (two different texts defining the same `.subckt` name are "not yet
  supported"); import turns top-level `X` instances into blocks that
  carry the deck's `.subckt`/`.model` text, so a round trip keeps the
  hierarchy.
* Example `opamp_bandwidth`: our own single-pole macro model (100 dB,
  10 Hz pole, GBW 1 MHz, Rin 1 MΩ, Rout 75 Ω) in a gain-11 non-inverting
  amplifier; guide exercise 13 and an engine test pin its Bode numbers,
  and a golden checks the same deck against ngspice.
* Reversal / next: `.param` and `PARAMS:` with expressions (most vendor
  models need them), POLY/B sources, `.include` within the sandbox,
  blocks that open as their own schematic sheet.

## D28. Netlist parameters and expressions (round 22)
* `expr` is our own grammar for parameter values, written from general
  SPICE conventions; where programs differ we follow ngspice 42, checked
  by running it as a black box: `-2^2 = -4` (power binds tighter than a
  leading minus), `^`/`**` left-associative (`2^3^2 = 64`), `log` is the
  natural logarithm, `pwr(x, y) = |x|^y`, `min`/`max` take exactly two
  values (ngspice silently mis-handles three), comparisons and `c ? a : b`
  give 1/0. `pi` and `atan2` are our additions (ngspice parameters have
  neither; the guide says so). Every intermediate result must be finite;
  division by zero, `sqrt`/`ln` out of domain and overflow are errors.
  Bounds: 4096 bytes, 1024 tokens, depth 64.
* Scoping (also checked against ngspice): deck `.param` cards may appear
  anywhere and refer forward; the last definition of a name in a scope
  wins; a subcircuit instance sees its given values first (they replace
  the defaults, and defaults may use them), then its defaults and local
  `.param` cards, then whatever the placing level sees (dynamic scoping,
  so an inner definition can use a parameter of the instance above it),
  up to the deck. Resolution is a depth-first walk with an explicit stack
  (a 2000-long chain is fine) that names a cycle; a per-parse budget of
  64 MiB of evaluated expression text bounds hostile decks.
* Values are substituted as text before a card is tokenised: each
  `{expr}` / `'expr'` becomes the shortest exact (`{:e}`) form of its
  value, so the existing card parsers and error messages stay unchanged
  and results are bit-identical to writing the number. `.model` cards are
  parsed per instance inside a definition (their values may depend on
  instance parameters).
* `PARAMS:` is optional on both `.subckt` and `X` lines (`name=value`
  pairs after the ports); an `X` value is evaluated in the placing scope
  and must name a declared parameter.
* Schematic: `SubcircuitDef.params` keeps each parameter's name and
  default text (for display; the engine evaluates the model). A block's
  values live in `Component.params`; the document accepts exactly the
  definition's names, a replaced model must keep the names blocks use,
  and switching a block's model checks them too. Command schemas allow
  any number-valued parameter name (`additionalProperties` as a schema,
  at most 256); the document still rejects names a part does not take.
* Export writes `x2 in out2 rclp fc=1e4`; import restores the values.
* Example `param_lowpass`: one RC low-pass model, two blocks (fc 1 kHz
  and 10 kHz) with 1 MΩ probe loads; guide exercise 14 and an engine test
  pin its numbers and compare with a golden.
* Reversal / next: POLY and B sources, `.func`, `.include`/`.lib` within
  the sandbox, `.step` parameter sweeps, a parameter as a DC sweep
  variable.

## D29. Behavioural sources, POLY and .func (round 23)
* One element kind, `Behavioural { current, expr, inputs }`, covers `B`
  sources (`V=`/`I=`), `E`/`G` with `VALUE=` (also `VOL=` for E, `CUR=`
  for G) and `E`/`G`/`F`/`H` with `POLY(n)`. `inputs` are the circuit
  quantities the expression reads (`v(a)`, `v(a, b)`, `i(vname)`), in
  first-use order; `time` and `temper` are read at evaluation, parameters
  are bound to numbers when the card is read.
* The expression is evaluated with forward-mode derivatives (value plus
  slope per input) and stamped as its Newton linearisation
  `f0 + Σ s·(x − x0)`: a current output on the KCL rows, a voltage output
  on its own branch row. AC uses the slopes at the operating point. The
  element always counts as nonlinear. A slope that is not finite is an
  error (as in ngspice, `x^0.5` at 0 fails).
* Conventions measured on ngspice 42 as a black box: an `I=` current flows
  from n+ through the source to n-; `i(b1)` of a `V=` source follows the
  voltage-source sign; `u(x)` is 1 for x > 0; POLY terms come in the order
  constant, degree 1, degree 2, ... with earlier controls' exponents
  falling first (`x1², x1·x2, x2²`), and a single coefficient is a
  constant.
* Powers (also measured): `x^y` and `x**y` are `|x|^y` everywhere; in
  parameters `pow` keeps the sign of x and `pwr` is `|x|^y`; in
  behavioural sources `pow` is `|x|^y` and `pwr` keeps the sign. A `.func`
  body follows the rules of the place it is called from. This changes the
  round-22 `^` of a negative base (it used the signed power).
* `.func name(args) {body}` (optional `=`, quoted or bare body) is scoped
  like parameters (deck, library and subcircuit levels) and expanded at
  the call; it may call functions defined before it and read parameters
  of the calling level. Built-in names cannot be redefined. Bounds: 1024
  functions per scope, 32 arguments, 65 536 expanded terms per expression,
  tree depth 1024, and expansion counts against the deck's evaluation
  budget, so doubling or deeply nested definitions stop with an error.
* Writing: `B` sources print their expression fully parenthesised with
  probes by name; `E`/`G` keep their names with `VALUE=`, POLY sources are
  written back as `POLY(n)` cards; ngspice reads the written decks to the
  same numbers. Expressions compare equal when they print the same.
* Schematic: a block's model text may hold B/POLY sources and `.func`;
  a top-level B or POLY source in an imported deck is refused with
  "not yet supported" (no schematic part yet). Example `am_modulator`: a
  multiplier block (`B1 out 0 V=k*v(x)*v(y)`) makes a 50 % AM signal;
  guide exercise 15 and an engine test pin its numbers; six ngspice
  goldens (op, transient, AC, POLY sweep, `.func` in subcircuits, the
  example).
* Reversal / next: a schematic part for B sources (expression in the
  inspector), `.include`/`.lib` in the sandbox, `.step`.

## D30. Behavioural source parts in the schematic (round 24)
* Two part kinds, `behavioural_voltage` and `behavioural_current`
  (prefix `B`, pins 1/2, diamond symbol marked "B"), whose value is the
  expression. Expressions may be 1024 bytes (other values stay at 64);
  they are read case-insensitively, without parameters or `.func`, with
  `v()` naming nets and `i()` naming parts. `schematic.add_component` and
  `schematic.set_value` check the syntax (a `bad_value` diagnosis on the
  part); the simulation checks the names.
* A behavioural input on a net no part terminal connects to is an error
  naming the net (in netlists too), instead of a singular matrix.
  Sensing does not connect: a source that only feeds a `v()` needs a load
  in the schematic (three goldens gained a 10 kΩ load for this; values
  unchanged).
* Import: top-level `B`, `VALUE=` and `POLY` sources become these parts
  with their expression printed by name, and `F`/`H` sources become
  `gain*i(vname)` parts, so every golden deck but the 4-terminal MOSFET
  one imports and reproduces ngspice.
* `schematic.label_wire {a, b, net}` names (or with null un-names) the net
  of a wire; the net's other wire labels are cleared so the name is
  exact; `0`/`gnd` and a name another net uses are refused. The wire
  inspector edits it; the part inspector has an expression field; sheet
  labels longer than 16 characters are shortened.
* Example `soft_limiter`: RC filter then `2*tanh(3*v(f))`; guide section
  in exercise 15 and an engine test pin its numbers.
* Reversal / next: single-pin net labels and power ports (would remove the
  load workaround), `.include`/`.lib` in the sandbox, `.step`.

## D31. `.include` and `.lib`, limited to the deck's folder (round 25)
* `.include path` / `.inc path` insert a whole file; `.lib path section`
  inserts the lines between `.lib section` and `.endl`. Section names
  ignore case, paths keep it and may be quoted. A relative path is
  relative to the folder of the file whose card names it; a file inserted
  whole leaves out its sections; `.end` inside an inserted file is
  ignored. All observed on ngspice 42 as a black box.
* spice-core reads no files: `include::expand` takes a `Source`, and
  `netlist::parse_with` / `spice_io::import_with` pass one through. Parse
  errors inside an inserted file read `netlist line N: models/x.lib line
  M: ...`, N being the deck card that led there.
* The engine's `FolderFiles` serves only files inside the folder of the
  deck given to `document.open` (or below it), after following links:
  `..`, absolute paths and links that leave it are refused. Pasted text
  (`document.import_spice`, the browser, the model window) has no folder,
  so `.include`/`.lib` there is "not yet supported" with a hint. Limits:
  16 levels, 256 reads, 8 MiB in all.
* What the files define is copied into the document (a saved `.json`
  needs no model file). A block's definition keeps only its `.subckt`,
  the definitions it instantiates, the `.model` cards they mention and
  every `.param`/`.func` (`netlist::library_for`, by word, so it keeps
  too much rather than too little).
* SI prefixes are exact decimal shifts (`100n` is the double nearest
  1e-7, not 100 × 1e-9), and imported part values are written `470`,
  `4.7k`, `100n`, `1.5meg` when that reads back exactly.
* Example deck `examples/spice/zener_corners` (exercise 16), pinned by an
  engine test; golden `include_lib_op` (nested includes, a section that
  includes a section of its own file).
* Reversal / next: a project file listing extra model folders; `.step`;
  single-pin net labels and power ports.

## D32. Parameter sweeps (round 26)
* `.step` is not an ngspice card (ngspice 42 reports "unimplemented dot
  command"), and its syntax comes from commercial simulators, so decks
  do not get it (clean room); a deck using it keeps failing with the
  directive named. Sweeps are an engine command instead.
* `.dc Rname start stop step` sweeps a resistor's resistance, as ngspice
  does (black box); the netlist, `sim.run_dc` and the DC window accept a
  resistor. Golden `dc_resistor_sweep`.
* `sim.step {ref, param?, values, analysis, params, signals}` runs
  `sim.run_op`/`run_tran`/`run_ac`/`run_dc` once per value (1..=32) of a
  part's value (R, C, L, E, G), one of its parameters (`param`, e.g. a
  transistor's `bf` or a block's `fc`) or the temperature (`ref:
  "temp"`), each on a copy of the document (the design is unchanged).
  Inner params go through the analysis' own schema. Signals (1..=8) come
  back once per value named `v(out) #2 C1=1u` (the number keeps the
  value order in sorted lists). Transients go on one uniform grid as
  fine as the finest run (at most `max_points`); operating points become
  a DC result against the stepped value. The merged result replaces the
  session's last result of that kind, so the plots show the family.
* Desktop: Simulation → Parameter sweep… (part or temperature, values
  as text, analysis, signal). Exercise 17 (RC step response for three
  capacitors) is pinned by an engine test.
* Next: nested sweeps in the window (DC families are already possible),
  `.param` names as sweep variables once the document has global
  parameters.

## D33. Four-pin MOSFET parts (round 27)
* New part kinds `nmos4` / `pmos4` (prefix `M`, pins `D G S B`) share the
  three-pin parts' models, parameters and defaults; only the bulk node
  differs. The symbol brings the bulk lead out to the right as pin `B`
  at (3, 0); the label moves above that lead.
* An open bulk is an unconnected-pin error like any other pin (no
  implicit tie), so a design never guesses where the body goes.
* Import: an `M` card whose bulk is its source stays a three-pin part;
  any other bulk gives a four-pin part with the bulk wired, so every
  golden deck now imports (`mos_transfer_dc` included).
* Example `mos_body_effect` (exercise 18): two followers from one gate,
  bulk on the source vs on ground; golden `mos_body_parts` (ngspice 42,
  VG = 3 V: 1.644780 V and 1.433192 V), pinned by an engine test.
* Next: MOSFET level 3 (needs its own goldens), then BSIM-class models.

## D34. MOSFET level 3 (round 28)
* Equations from the public SPICE2 description (Vladimirescu & Liu,
  UCB/ERL M80/7, 1980; Antognetti & Massobrio ch. 4): DIBL `ETA`, narrow
  width `DELTA`, short channel `XJ`/`NSUB`, mobility `THETA`, velocity
  saturation `VMAX`, channel-length modulation `KAPPA` and weak inversion
  `NFS` (`crates/spice-core/src/mos3.rs`). No simulator source was read.
* What the papers leave open was measured on ngspice 42 as a black box
  (probe decks of single devices on ideal sources, 1e-14 agreement):
  * without `VMAX`, `ΔL = xd·√(KAPPA·f)` uses `f = vds − 7/8·vdsat` above
    saturation and `f = vdsat/8·(vds/vdsat)⁸` below it (smooth, so the
    linear region already shortens a little);
  * with `VMAX` there is no shortening below saturation and above it
    `ΔL = √(a² + KAPPA·xd²·(vds − vdsat)) − a`, `a = KAPPA·xd²·vc·(vc +
    vdsat)/(2·Leff·vdsat)`;
  * past `ΔL > Leff/2` the length is `Leff²/(4·ΔL)`;
  * `Fs = 1` unless both `XJ` and `NSUB` are given; `U0` follows `KP`'s
    `T^−1.5` law (velocity saturation uses it);
  * the Meyer capacitances use `von` and the model's `vdsat` (floored at
    25 mV as for level 1).
* Derivatives come from forward-mode automatic differentiation (a small
  `Dual` type), so they are exact. ngspice's level-3 conductances are
  approximations (we measured up to ~7 % against finite differences of
  its own current), so level-3 AC gains differ from ngspice by that
  much; DC, sweeps and transients agree. No level-3 AC golden for that
  reason.
* Constants: oxide capacitance now uses the SPICE vacuum permittivity
  8.854214871e-12 F/m (3e-6 above SI) for both levels, so cards extracted
  with SPICE simulators reproduce. Boltzmann and charge stay the exact SI
  values; ngspice 42 uses CODATA 2014 ones, which shows as ~4e-6
  relative in weak inversion (`mos3_transfer_dc` allows 1e-5).
* Card rules: `LAMBDA` at level 3 is an error (ngspice ignores it with a
  warning); level-3 names at level 1 are refused; `NSUB` without `VTO`
  or `PHI` is "not yet supported" (their derivation from `NSUB`, `NSS`,
  `TPG` is not implemented); `GAMMA` missing with `NSUB` is
  `√(2·q·εsi·NSUB)/Cox`; `TOX` defaults to 100 nm at level 3. `CJSW`/
  `MJSW`/`NSS`/`TPG` are accepted without effect (perimeters `PD`/`PS`
  are only accepted as 0). `RSH` with instance `NRD`/`NRS` (default 1
  square) adds series resistance where `RD`/`RS` are 0 (both levels).
* Held at 0: the published short-channel factor turns negative when `XJ`
  is large against `L`; ngspice then returns negative currents, we hold
  `Fs ≥ 0` so the device stays physical.
* Fix found on the way: a p-channel threshold moved the wrong way with
  temperature (the band-gap term changed sign); golden `mos_pmos_hot_op`.
* Parts: `level` is a document parameter of the MOSFET parts (1 or 3,
  shown first in the inspector) next to the level-3 ones; example
  `mos_short_channel` (exercise 19) puts the NMOS part at both levels.
* Next: BSIM-class models (BSIM3v3) need their own careful black-box
  plan; hierarchy sheets / op-amp realism come first on the roadmap.

## D35. Multi-select, copy/paste and wire corners (round 29)
* Order of the next rounds agreed after a review with the maintainer
  (ROADMAP.md "Next, by round"): schematic editing, parts, live
  simulation, PCB, then the MCU. PCB before Arduino is provisional.
* Wires stay pin-to-pin connections (exact connectivity). A wire may carry
  bend points (`Connection.corners`, grid units, from `a` to `b`, at most
  64, optional in the v1 JSON so older files load unchanged). Each leg
  between two points is drawn as the same L route as before; corners
  never reach the netlist. Moving a group shifts the corners of wires
  inside it; wires to the outside keep theirs.
* New commands: `schematic.move_components` (offset), `rotate_components`
  (a quarter turn about the grid point nearest the middle of the parts'
  positions, rigid, wires inside turn too), `remove_components`, `copy`
  (non-mutating, returns a `clip`), `paste` (`dx`/`dy`, default 4, 4),
  `set_wire_corners`; `schematic.connect` takes `corners` so a wire
  drawn by clicks is one undo step.
* A clip (`format: "circuitcraft.clip"`) holds the parts, the wires
  between them and the subcircuit definitions their blocks use. It is
  hostile input: it must validate as a schematic of its own, fit the
  document limits and keep positions in range, or nothing changes.
  References free in the target are kept (cut and paste keeps names),
  others get the next free designator of their kind. Net labels already
  used in the target are dropped, so a pasted copy never joins the
  original by name. A definition with the same name must be identical.
* UI conventions (general CAD practice): a selection box dragged
  rightwards picks parts wholly inside it (solid frame), leftwards every
  part it touches (dashed frame); Shift/Ctrl+click toggles a part; Ctrl+A
  all; dragging any selected part moves the group; R and Delete act on the
  group. Clicking a pin starts a wire drawn by clicks (each click on the
  sheet adds a corner, a pin ends it, Backspace removes the last corner,
  Esc cancels); the old press-and-drag from pin to pin still works. A
  selected wire shows corner handles: drag to move, drag the wire to add,
  double-click to remove; "Remove corners" in the inspector.
* Clipboard: the platform's copy/cut/paste events carry the clip as JSON
  text (desktop and browser), with an in-app copy as fallback. Text that
  is not a clip is ignored. Paste puts the clip's top-left part at the
  pointer; Ctrl+D pastes just below the selection.
* Not done: junction dots/T-joints in the middle of a wire, buses, wire
  dragging that keeps right angles when parts move (rubber-banding with
  new corners).

## D36. No Claude/Anthropic brand colours (maintainer's rule, 2026-12-22)

* The maintainer asked that no Claude/Anthropic brand or theme colour
  appears anywhere in the program, now and in every later round: light
  and dark themes, desktop and browser, icons, plots, PNG/SVG exports, the
  web page and the guide's screenshots.
* Palettes (`crates/ui-egui/src/theme.rs`): cool grey chrome, a pure
  white sheet with a cool grey grid, green wires, violet net labels, blue
  selection and probes, a neutral graphite cursor, a magenta fifth trace
  and an olive/yellow warning tone. LED glow is pure red. The headless PNG
  capture (`engine::capture`) uses the same white sheet and trace colours.
* Gate: `cargo xtask colours` (also part of `ci`) reads every colour
  literal in `crates/` and `apps/` (`rgb(..)`, `from_rgb*`/`from_rgba_*`,
  `[r, g, b, 255]`, CSS `rgb()`/`rgba()`, `#rrggbb`) and refuses
  `Color32::ORANGE`/`BROWN`/`KHAKI`, any colour of the orange /
  terracotta / tan hue band (8°–45°, saturation ≥ 0.25), any warm neutral
  (chroma ≤ 40 with red above blue: cream, beige, warm grey) and anything
  within ΔE76 12 of the brand tones. Pure or cool whites and greys,
  reds, yellows, greens, blues and violets stay allowed.
* Reversal: none intended; widen the gate rather than narrow it.

## D37. Power ports, net labels and native file dialogs (round 30)

* Two single-pin parts name nets: `power_port` (prefix `PWR`, a bar with a
  lead, pointing down when the name starts with `-`) and `net_label`
  (prefix `LBL`, a flag sized to its name). The part's value is the net
  name: 1–32 characters of letters, digits, `_`, `+`, `-`, with at least
  one letter or digit.
* Every port, label and wire label with the same name is one net, whatever
  the case (SPICE lowercases node names). `GND` and `0` are ground. A
  wire label (`schematic.label_wire`) that names another net now joins it
  instead of failing.
* Net name priority: ground `0`, then the alphabetically first power
  port, then the first net label, then the first wire label, then `N<k>`
  skipping names already in use.
* A port names a net, it does not drive it. A pin whose only connection is
  a name returns "pin … reaches no other part (only the net name …)";
  ERC warns `unused_label` for a name that reaches no pin. Net symbols are
  left out of the SPICE deck, the part count and the signal list.
* SPICE import keeps `+`/`-` in node names and makes imported labels
  unique case-insensitively (`+12v` and `-12v` used to collide).
* Desktop Open and Save as use the system file dialog (`rfd` 0.17, MIT,
  xdg portal with a zenity fallback on Linux); without either the path
  prompt opens, and File → Open path or link… always opens it. Save writes
  back to the opened or saved file; a new design asks for a name. rfd 0.18
  needs Rust 1.92 and the workspace declares 1.88, so 0.17 stays until the
  MSRV moves.
* Example `split_supply` (±12 V rails, divider, OUT labels, exercise in
  the guide's section 8). Op probes sit at a real part's pin.
* Not done: hierarchical ports between sheets, bus labels, off-page
  connectors.

## D38. Printing, PDF export and bill of materials (round 31)

* Sheet geometry (ISO 216 sizes, frame, zones, title block), symbol
  bounds, wire routes and label anchors moved from the UI to
  `engine::layout`, so the screen and paper draw the same thing; the UI's
  `editor` wraps them in egui types.
* `document.export_pdf` prints the schematic sheet at true scale (one grid
  unit = 2.54 mm, A4 … A0 landscape as on screen) and, unless `bom` is
  false, the bill of materials on A4 portrait pages. With `path` the PDF is
  written there (the MCP sandbox checks it like any path), otherwise it is
  returned as base64 (browser download). `lang` picks the captions'
  language (`cc_i18n`, which the engine may now use); `monochrome` draws
  black only.
* Own PDF writer (`engine::pdf`, PDF 1.4 subset of ISO 32000-1): standard
  Type 1 fonts only (Helvetica, Helvetica-Bold, Courier), so no font file
  is bundled; Flate-compressed content (`miniz_oxide`, already in the tree);
  no dates or random IDs, so output is deterministic. Viewers that stand in
  for the standard fonts may lack Ğ ğ İ Ş ş: those are composed from a
  letter and an accent glyph (breve, dot accent, cedilla); ı comes from
  `/Differences`.
* Print = the PDF opened in the system viewer (`xdg-open`, `open`,
  `start`), which owns printer choice and settings; on the web the PDF is
  downloaded. A direct printer API is platform-specific and not pure Rust.
* `design.bom`: lines group parts by kind, value and parameters, sorted by
  the first reference in natural order (`R2` before `R10`). Net symbols are
  never listed; sources and controlled sources model the bench and are
  listed only with `include_sources`. CSV follows RFC 4180 with CRLF, a
  chosen separator (`;` in the Turkish UI for spreadsheets with a decimal
  comma), a byte order mark when written to a file, and cells that would
  run as spreadsheet formulas (`=`, `+`, `-`, `@`) prefixed with `'`.
* Not done: footprint, manufacturer and part number columns (PCB rounds),
  multi-sheet designs, a print preview inside the app.

## D39. Switches, relays, fuses, lamps and DC motors (round 32)

* Solver primitives, checked against ngspice 42 run as a black box:
  `Switch` with a voltage (`S`, model `SW`: VT, VH, RON, ROFF) or current
  (`W`, model `CSW`: IT, IH) control. The switch closes when the control
  is above VT+VH and opens below VT−VH, both strict; in between it keeps
  its state. The initial state inside the band is `ON`/`OFF` on the card
  (default off), and a DC sweep carries the state from point to point.
  Defaults VT 0, VH 0, RON 1 Ω, ROFF 1e12 Ω as in SPICE3.
* A switch that flips makes Newton iterate again, also when the flip
  happens at the convergence check, so no point is returned with the old
  state. In a transient the crossing is located inside the step
  (`event_fraction`, resolution 1e-4 of the step): the step is retried to
  stop just before the crossing, then a short step crosses it; a step
  with an event skips the error check and restarts the integrator as a
  breakpoint does. Switching times are within nanoseconds of the exact
  crossing.
* Fuse (`ElementKind::Fuse`, not in SPICE): cold resistance R; heating
  dE/dt = i² − E/τ with τ = I2T/IMIN², so a current below IMIN never
  melts it; it melts when E reaches I2T and stays open (1 GΩ) for the
  rest of the run. Exported to SPICE as its cold resistance with a
  comment.
* Parts are rated the way catalogues rate them; parameters left unset
  follow the rating and the inspector shows them (`parts::default_of`):
  * `switch`, `push_button`, `switch_spdt`: RON 10 mΩ / ROFF 1 GΩ
    resistors set by `closed`, `pressed`, `position` (changed by hand
    for now; clicking them during a run is round 33).
  * `relay` (`5V`): coil R = V²/0.36 W and L = R·2 ms; a behavioural
    source turns the coil current into a voltage (|i|·R) that drives a
    normally-open and a normally-closed `S` switch; pick-up at 75 %,
    drop-out at 10 % of the rated voltage, contacts 50 mΩ / 1 GΩ. No
    contact bounce.
  * `fuse` (`1A`): R = 0.1 V / In, IMIN = 2·In, I2T = In²·1 s.
  * `lamp` (`12V 5W`): filament current v/(Rcold + (Rhot − Rcold)·T),
    Rhot = V²/P, Rcold = Rhot/10; the thermal node T is driven by
    (v/V)^0.51 through 1 Ω ∥ τ (50 ms), so T = 1 at the rated voltage
    and the hot current grows about as V^0.5, as a tungsten lamp's does.
    A cold lamp draws about ten times its rated current.
  * `dc_motor`: Ra 2 Ω, La 1 mH, kt 5 mN·m/A, J 1e-6 kg·m², b 4e-7
    N·m·s/rad, load torque 0; back-EMF kt·ω as an E source and torque
    kt·i as an F source into a speed node whose capacitance is J and
    conductance b, scaled so the node reads in rpm.
  Element groups are named `<ref>.<inner>` (`k1.lcoil`, `la1.th`,
  `m1.rpm`), so their signals say which part they belong to; the scope
  starts them hidden except a motor's speed (hidden too in the live
  simulation, D40, where the sheet shows it).
* Unwired changeover contacts (`switch_spdt` 1/2, relay NO/NC) are not
  ERC findings; their contact is left out of the netlist.
* SPICE import names a controlling element by the reference it gets in
  the schematic and expression nets by the schematic's net names, so a
  part exported as elements imports back to the same circuit (inner
  nodes come back as nets named without the dot).
* Goldens: four switch decks (S transient with a SIN control and RON
  1 kΩ, S DC sweep downwards, S `.op` with ON, W transient), and the
  lamp and motor parts against element-level decks; the engine compares
  the parts themselves with the latter. `relay_lamp` example: pick-up
  and drop-out times, inrush and a 0.25 A fuse melting on it are pinned
  by tests (guide exercise 20).
* Not done: clicking switches during a simulation (round 33), contact
  bounce, motor saturation and brush losses, a lamp's light output,
  thermal fuses with ambient temperature.

## D40. Live simulation (round 33)

* The solver gained resumable transients: `run_tran_segment(c, spec,
  from)` runs from a `TranCheckpoint` (time, solution, every element's
  state incl. switch and fuse flags, step history and next step) to an
  absolute `tstop`, so sources keep their phase. A checkpoint continues
  a circuit with the same elements and nodes (`fits`); values may
  differ, which is how a thrown switch acts at once. Four segments of a
  run match one run within 1e-6 V, and the same segments give the same
  numbers (test in spice-core).
* Engine commands, so agents get the same as the UI:
  `sim.live_start` (operating point at t = 0, indicators),
  `sim.live_advance {dt ≤ 1 s}` (one segment with tstep = dt/20 against
  the document as it is now; returns time, indicators, last values and a
  short decimated trace), `sim.live_stop`, and `schematic.toggle`
  (switch `closed`, push button `pressed`, changeover `position`; an
  undoable document change). A structural change restarts the run at
  t = 0 (`restarted: true`). The run lives in the session; segments are
  pure functions of the session state and `dt`.
* Indicators: LED `level` = current / 20 mA, lamp `level` = filament
  temperature (1 at the rated power), motor `rpm`, fuse `blown`, relay
  `energised` (its NO contact's switch flag), hand switches' states.
* UI: Live simulation button and F6, speed 1:1 … 1:1000 (simulated time
  per real time, from egui's input clock, at most 0.1 s per frame),
  simulation time in the toolbar; LED glow (red) and lamp glow (yellow,
  `theme` roles `led_glow`, `lamp_glow`), relay drawn pulled in with its
  coil filled (`energised`), melted fuse crossed out, motor rotor mark
  turning (at most 0.6 rad per frame so fast motors do not alias) with
  its rpm; net voltage boxes follow the run; the scope shows the last
  4000 samples. A press on a switch toggles it, a push button is held
  while the pointer is down; such a press neither selects nor drags.
  Other analyses, New and examples stop the live run.
* The examples menu is grouped by topic (`examples::TOPICS`, `topic()`)
  so 22 examples fit on screen; `live_panel` is the live example (guide
  exercise 21) with freewheeling diodes across the relay coil and the
  motor.
* Not done: potentiometers and adjustable sources for live use, seven-
  segment displays and other indicators, recording a live run to a file,
  live simulation of the MCU (rounds 37–39).

## D41. Footprints and part placement (round 34)

* Footprints are parametric (`pcb_geom::footprint::by_name`): every name
  in `CATALOGUE` (47) and every member of the families in `PATTERNS`
  (`CHIP-0805`, `AXIAL-<pitch>`, `RADIAL-<pitch>-D<dia>`, `DIP-<n>[-WIDE]`,
  `SOIC-<n>`, `HEADER-<r>X<n>`, `TERMINAL-<n>`, …) is computed from the
  package's nominal size with our own land rules: pads, drill, silkscreen
  and a courtyard (pads and body + 0.25 mm, on a 0.05 mm grid). Origin =
  centre of the pads. Pads of one part with the same name are joined
  inside it (tactile switch legs, SOT-223 tab). A test keeps pads of
  different pins at least 0.2 mm apart and 0.15 mm of copper around holes.
  Names, not footprints, are stored in the schematic; placements store the
  built footprint so a board stays as it was made.
* Board coordinates: nanometres, y up, seen from the top. A placement turns
  by quarter turns counter-clockwise and a bottom-side part is mirrored in
  x first; all exact on integers.
* A component's `footprint` is `None` (its kind's default), a name, or
  empty (off the board); `pad_map` overrides pin → pad. Default pinouts:
  a diode's pad 1 is its cathode, TO-92 E-B-C (MOSFET S-G-D), TO-220 and
  SOT-223 B-C-E (G-D-S), SOT-23 B-E-C (G-S-D), single op-amp DIP-8/SOIC-8
  − in 2, + in 3, out 6; else pins by name, else in order. Two pins on one
  pad is an error. Net symbols never get a footprint; controlled and
  behavioural sources, subcircuit blocks and 4-pin MOSFETs have none by
  default; sources, lamps and motors default to a terminal block, hand
  switches to a pin header (panel parts wired to the board).
* `pcb.update_from_schematic` is the forward annotation: placed parts keep
  place, side and rotation; footprints, values and pad nets follow the
  schematic; deleted parts go. New parts are laid out like the schematic
  (one sheet unit = 1.905 mm, same rotation), moved onto the 1.27 mm grid
  off each other (`place::legalize`: nearest free grid spot, rings searched
  in a fixed order, 0.5 mm between courtyards), then the outline is fitted
  (3 mm margin, whole millimetres) when there was none; on an empty board
  with an outline they start at its corner; on a board with parts they go
  right of it. `pcb.arrange` does the layout again for all parts.
* `pcb.place`, `pcb.move`, `pcb.set_outline` (rectangle), `pcb.inspect`
  (pads with nets, ratsnest, placement problems), `pcb.footprints`,
  `schematic.set_footprint`: 54 commands. Commands that change only the
  board keep simulation results.
* Ratsnest: per net a minimum spanning tree over the pads (Prim, exact
  squared distances, ties to the earlier pad); pads joined inside a part
  get no line. Traces do not yet reduce it (round 35).
* DRC adds `courtyard_overlap` (same side) and `outside_board` (exact
  point-in-polygon on integers, any simple polygon).
* UI: the PCB tab draws the board on a dark canvas in every theme
  (`theme::PcbPalette`: red top copper, blue bottom, silver through-hole
  pads, yellow top silk, violet bottom silk and board edge); parts are
  dragged on the grid (0.5–2.54 mm), R turns, F flips, arrows nudge;
  "Update from schematic" is highlighted while the board lags behind; the
  inspector offers footprints with as many pads as pins (or a known
  pinout) and shows the part's place on the board; the status bar counts
  parts, nets and connections still to make. The BOM has a footprint
  column and lines split by footprint.
* Not done: traces and routing (round 35), pours, Gerber of pads, drill
  files (round 36), non-rectangular outlines from the UI, free rotation,
  user-defined footprints, 3D view.

## D42. Copper, routing and the full DRC (round 35)

* Copper is exact shapes (`pcb_geom::copper`): round and oval pads, trace
  segments and vias are capsules (a segment swept by a disc), rectangular
  pads convex polygons. Gaps are closed-form distances in `f64`
  nanometres (exact for board coordinates). A sweep along x finds near
  pairs; touching copper (gap ≤ 0) and same-named pads of one part form
  connected groups (union-find).
* The ratsnest joins connected groups, not pads: a trace (or a chain of
  traces and vias) removes its airwire.
* DRC (`run_drc`) checks, against the board's own rules
  (`Board::rules`, default 0.15 mm clearance and trace width, 0.3 mm to
  the edge, 0.15 mm annular ring): `short`, `clearance`, `edge_clearance`,
  `annular_ring`, `min_trace_width`, `courtyard_overlap`, `outside_board`.
  Every violation names its items and, where it has one, a location (half
  way between the closest points). Copper of one net, of one pin and of
  one trace never conflicts with itself. `pcb_geom::drc::RULES` lists the
  rule ids (translated in the UI as `drc.rule.<id>`; messages stay
  English like other engine details).
* Router (`pcb_geom::route`): A* on a grid (default 0.3175 mm, coarser
  only past 1.5 M cells) with 8 directions, a cost of 60 per 45° and 200
  per 90° turn, no sharper turns, integer costs and a fixed heap order,
  so the same board always gives the same traces. Grid nodes are free,
  near (moves checked exactly against the obstacles of their bin) or
  blocked; the obstacles are other nets' copper on the layer
  (trace half-width + clearance) and the outline (half-width + edge
  clearance). A route may start on traces already joined to its first pad
  and end on traces joined to its last (T-junctions); an off-grid pad
  centre is reached by bending the last segment when that is clear. Only
  corners are kept.
* `autoroute` routes the ratsnest shortest airwire first (ties by net and
  pad names), trying the given layers in order (default bottom, then top;
  SMD pads only on their own layer), and reports what it could not route.
  Every example board routes completely with no violations (test).
* `Board::routing` holds the defaults for new copper: 0.5 mm traces, 0.3 mm
  router clearance (never below the DRC minimum), 0.4/0.8 mm vias, the
  router grid. `Board::validate` bounds counts (20 000 items, 4 096 points,
  1 024 pads per footprint), coordinates (±1 m) and rule values (≤ 10 mm)
  when a document is read.
* Commands (62 in all): `pcb.route_trace` (net from the copper at its ends;
  two nets is an error that names the short), `pcb.add_via`, `pcb.delete`,
  `pcb.unroute`, `pcb.route_connection`, `pcb.autoroute`, `pcb.set_rules`,
  `pcb.rules`; `verify.drc` uses the board's rules, takes edge and ring
  overrides and counts unrouted connections; `pcb.inspect` lists traces
  and vias.
* UI: a second PCB toolbar row with Select / Draw trace (W), layer, width,
  Autoroute and Remove traces; Check rules in the first row. Drawing: a
  click on copper with a net starts a trace at the pad centre, clicks add
  corners (straight, then 45°), a click on copper of the same net ends it,
  a click on another net's pad is refused with a message; Backspace takes
  back a corner, Esc drops it, a double click ends it, L lays it down,
  adds a via and goes on on the other layer. In Select, a click picks a
  trace or via (Del deletes it); a double click on an airwire routes it.
  The inactive layer is dimmed. The DRC runs whenever the board changed
  and marks each located violation (a crossed ring, message on hover); the
  status bar counts violations, traces and vias.
* Not done: push-and-shove or walk-around while drawing, dragging
  traces, net classes and differential pairs, inner layers in the UI.
  Copper pours, Gerber and drill output came in round 36 (D43).

## D43. Copper pours and fabrication output (round 36)

* A pour (`Board::pours`) is a net, a layer, an outline (empty = the whole
  board) and a clearance. Its fill is computed exactly in integer
  nanometres with the `i_overlay` crate (MIT OR Apache-2.0, integer
  boolean operations, fill rule non-zero): the outline cut to the board,
  minus the edge capsules (edge rule) and every other net's copper on the
  layer grown by max(pour clearance, DRC minimum), plus a 100 nm margin.
  Circles are circumscribed polygons with a 5 µm chord tolerance, so the
  fill never comes closer than the rule. The net's own pads get a relief
  ring with four spokes (trace width, ≥ the DRC minimum); pieces that
  touch none of the net's copper and pieces under 0.25 mm² are dropped.
* Fills are derived data: the registry refills every pour after any
  command that changed the board, the autorouter refills after each
  trace, and a document refills on load instead of trusting the file. The
  router ignores pours (they give way to new traces). Pour pieces are
  copper (`Shape::Region`), so connectivity, the ratsnest and the DRC see
  them; later pours keep clear of earlier ones of other nets.
* Gerber X2 (RS-274X, Ucamco specification 2023.08): format 4.6 in mm, so
  one coordinate unit is one nanometre and the board is written exactly.
  Copper has pads as flashes (C/R/O apertures; turned rectangles and other
  shapes as regions), traces as strokes with round apertures, vias, and
  pours as G36/G37 regions with holes as clear (LPC) regions in nesting
  order. Solder mask: pad openings 0.05 mm larger, vias tented. Silkscreen:
  footprint lines and circles plus references in a built-in stroke font
  (`pcb_geom::font`, our own 4×6 glyphs), mirrored on the bottom. Outline:
  0.1 mm profile line. File attributes (`.FileFunction`, `.FilePolarity`)
  name each layer.
* Excellon drill file: metric, decimal coordinates (no zero suppression
  ambiguity), one tool per diameter, plated holes only.
* The package (`pcb.export_fab`) is a deflate ZIP (PKWARE APPNOTE, our own
  writer over `miniz_oxide`, fixed 1980-01-01 timestamps so the bytes are
  deterministic) with seven Gerber files, the drill file and a README. It
  warns about unrouted connections and rule violations but still writes.
* Commands (65 in all): `pcb.add_pour`, `pcb.remove_pour`,
  `pcb.export_fab`; `pcb.inspect` lists pours with area and pieces.
* UI: a Copper pour menu (nets, ground first; remove all) on the PCB
  toolbar; pours drawn as screen-row spans under the traces (display
  only); File → Fabrication files (Gerber)… through the Save window, the
  path prompt or a browser download.
* Checked: the Gerber output renders as expected in an independent reader
  (pygerber, MIT), run as a black box; every example board takes a ground
  pour with no violations and exports (test).
* Not done: hatched pours, pour priorities, inner layers, non-plated holes
  and slots, pick-and-place and IPC-2581/ODB++ output, panelisation.

## D44. The ATmega328P core, its assembler and the MCU tab (round 37)

* `mcu_vsm::avr` runs the complete ATmega328P instruction set from the
  public AVR Instruction Set Manual and datasheet: `instr` decodes,
  encodes and prints every instruction (every used encoding round-trips,
  and its text reassembles to the same words); the CPU uses the manual's
  cycle counts, its flag formulas (checked against wide arithmetic for
  every operand pair), the data map (32 registers, 64 + 160 I/O, 2 KiB
  SRAM up to 0x08FF), the stack in SRAM, SLEEP and BREAK, and the
  interrupt rules (vector table of 2-word entries, the instruction after
  SEI/RETI runs first, 4 cycles to enter, 4 more to wake).
* Peripherals: GPIO ports B/C/D (PINx write toggles PORTx, pull-ups,
  MCUCR.PUD; PB6/PB7 crystal and PC6 RESET are not driven, as on the
  Uno), INT0/INT1 (level, change, edges), pin change interrupts, GPIOR.
  Peripherals not modelled yet stay in their reset state; writing any
  other value is a "not yet supported" fault naming the register, so a
  program never silently misbehaves (timer flag registers accept writes).
  Out-of-memory accesses, stack overflow/underflow, erased flash and SPM
  are faults with the program address.
* Pin reads see the bus level directly (no one-cycle synchroniser);
  floating inputs read 0. All sleep modes behave like idle.
* The assembler (`avr::asm`) is our own, Atmel style, with word
  addresses for code (`PC` is the current instruction), expressions,
  `.org/.equ/.def/.db/.dw`, the chip's register and bit names, and every
  error with its line. Intel HEX writing joins the existing reader.
* `mcu.*` commands (73 in all): `mcu.assemble`, `mcu.disassemble`,
  `mcu.run` (headless from reset, timed inputs, pin changes with times)
  and a session chip (`Session::mcu`): `mcu.load`, `mcu.step`,
  `mcu.set_input`, `mcu.state`, `mcu.reset`. A run stops at BREAK, a
  fault, a sleep nothing can wake or its cycle budget (≤ 100 M cycles). A
  cycle-limited step lets a sleeping chip with interrupts enabled sleep
  on, since an input may come later.
* UI: a Microcontroller tab with an assembly editor (the line about to
  run and error lines highlighted), Assemble and load, Step, Run in real
  time (×1 … ×0.001), Reset, three translated examples, Save HEX; the
  panel shows time, cycles, PC/SP, the next instruction, SREG, the
  registers and the Uno pins (with Arduino numbers) that a click drives
  from outside.
* Next (rounds 38–39): Timer0/1/2, USART, ADC, EEPROM, watchdog (enough
  for Arduino IDE sketches), ELF loading, then the Arduino Uno part on
  the schematic: pins stamped through `bridge::DriveModel` and read
  through `bridge::Thresholds` during transient and live simulation.

## D45. ATmega328P peripherals, serial monitor and HEX files (round 38)

* `mcu_vsm::avr` now models Timer0/1/2, the USART, the ADC, the EEPROM,
  the watchdog and every sleep mode from the ATmega328P datasheet
  (DS40002061) chapters, in separate modules (`timer`, `usart`, `adc`,
  `eeprom`, `wdt`). Each instruction runs, then `advance` ticks the
  peripherals by its cycles, so a peripheral event lands at the end of
  the instruction that crossed it (at most 4 cycles late; interrupts are
  only taken between instructions anyway). Prescalers run freely from
  reset; a counter event happens on the timer clock that leaves the
  matching value; double-buffered OCRs update at BOTTOM or TOP as the
  datasheet tables say; Timer1's 16-bit registers go through TEMP.
* Clock domains follow the sleep mode table: power-down and power-save
  stop the timers (their prescaler bases shift), only the EEPROM and the
  watchdog keep running, and INT0/INT1 wake there only on a low level.
  Wake-up takes 16K cycles from power-down/power-save, 6 from standby.
* USART: transmit frames are driven bit by bit on TXD (PD1) so the pin
  record shows them; receive takes whole bytes from outside, back to
  back at the set baud rate, and holds them until RXEN (a two-byte FIFO
  with data overrun). A bit-level RXD input is not modelled yet.
* ADC: result floor(V·1024/Vref) from the pin voltage (`pins::Input::
  Volts`), AVCC = 5 V, 1.1 V bandgap, temperature sensor 0.314 V; the
  first conversion takes 25 ADC clocks, then 13 (13.5 when
  auto-triggered); triggers fire on the rising edge of their flag. A
  floating input reads VCC/2. AREF, ADC6/7 (TQFP only) and the
  comparator trigger are "not yet supported".
* The watchdog runs from its 128 kHz oscillator (16 ms = 256 000 cycles
  at 16 MHz) with the timed WDCE sequence; a watchdog reset keeps SRAM,
  registers, EEPROM and the cycle count, as on the chip.
* Cross-check: avr8js 0.21.1 (MIT) is run as a black box by
  `scripts/avr8js-crosscheck` on the same programs. Timer intervals,
  CTC, phase-correct PWM, Timer2 and serial bytes agree; avr8js's fast
  PWM high time is one timer clock shorter (504/1544 vs 512/1536 cycles
  for OCR0A = 63 at /8). We keep the datasheet's OCR+1 clocks, which the
  datasheet's own formula and the known "OCR = 0 gives a narrow spike"
  behaviour confirm. avr8js does not drive the TXD pin.
* Engine: `mcu.run` inputs take `volts` and `serial`; `mcu.serial_send`
  (74 commands); results add `serial`, `usart`, `adc`, `pwm`, `timers`,
  `sleep_mode`, `resets` and an optional EEPROM window. A sleeping chip
  keeps idling while a peripheral is busy.
* UI: the Microcontroller tab gains a serial monitor (baud, send line
  with an optional newline, clear), A0–A5 voltage sliders, a PWM list
  with glowing pin cells, a timer list, Open HEX… (native dialog, path
  prompt, browser upload) and four new examples. An opened HEX file is
  shown disassembled; the listing is used only when it assembles back to
  the same words, otherwise the HEX is loaded directly.
* Not verified: a sketch compiled by avr-gcc in the Arduino IDE. avr-gcc
  is GPL and is not run in this project, so no such HEX is available as
  a test fixture; the reference programs are written in assembly here.
  SPI, TWI, the analog comparator, CLKPR and SPM still fault.
* Next (round 39): the Uno part on the schematic, with its pins stamped
  into transient and live simulation.

## D46. Arduino Uno on the schematic — solver and processor side by side (round 39)
* Kind `arduino_uno` (prefix U). Pins: 5V, 3V3, GND, A0–A5, D0–D13; only
  GND must be wired. The program is part of the component
  (`Component::program`, assembly text or Intel HEX, size-bounded), so it
  is saved, undone and copied with the drawing. VIN, RESET, AREF and
  IOREF are left out.
* No rollback: `spice-core` takes one step, then hands it to the devices
  (`CoDevices::run`), which see the node voltages interpolated linearly
  over it. If a pin's drive changes inside the step, the step is solved
  again up to that instant, the resistances change, and a 10 ns backward
  Euler step carries the circuit across the edge. The processor never
  reads a voltage the solver has not reached, and an edge lands on its
  cycle. The solver knows nothing of processors: a device only changes
  resistances.
* Electrical model per wired pin: one resistor to 5 V and one to GND,
  25 ohm on (datasheet output curves near 20 mA), 35 kohm pull-up
  (datasheet 20–50 kohm), 1 Gohm off. The 5 V rail is a source behind
  0.1 ohm, 3.3 V behind 0.5 ohm. Inputs read with a Schmitt trigger at
  0.3 / 0.6 Vcc. Not modelled: pin current limits, clamp diodes, pin
  capacitance, USB supply limits.
* `.op`, `.dc` and `.ac` hold the chip in reset (pins are inputs), so
  their meaning does not depend on when a program is looked at. The
  transient starts from that point.
* Speed: peripherals advance only when something can happen
  (`step_lazy`), checked against full stepping. The `uno_panel` example
  runs 2 s of circuit in about 0.33 s (release build, cloud machine). One
  board's transient is limited to 100 s.
* An LED's live `level` is its mean over the frame, each step counted
  with its end value, so PWM dims it.
* Refused with "not yet supported": SPICE export of a circuit with an Uno.
  Serial text to the board comes from `mcu.serial_send`; a bit stream on
  D0 from the circuit is not read.
* Still not verified: a HEX compiled by the Arduino IDE (see D45).

## D47. Realistic op-amp, noise and Monte Carlo (round 40)
* Op-amp: a new kind `opamp_real` with supply pins beside the ideal
  `opamp`, whose meaning (and golden) does not change. The macro model is
  ours: a saturating transconductance stage into 1 nF (`gbw`, `sr`), a
  clamp `voh`/`vol` away from the rails, an output resistance with a
  current limit fed from the supplies, bias, offset, quiescent current and
  noise. It is built from existing elements (behavioural currents, R, C),
  so the solver needed nothing new and the deck exports to SPICE; two
  goldens compare it with ngspice.
* The value names a type (LM741, LM358, TL072, NE5532, MCP6002) whose
  typical datasheet figures are the defaults of all 14 parameters. No
  vendor model is read. Any other name takes the LM741's figures and the
  inspector says so. `vos` is 0 in every type: its sign is random, so it
  belongs in a Monte Carlo run. Not modelled: PSRR, CMRR, input range,
  second pole, drift.
* Dual packages (all but the LM741) map to their first amplifier; the
  second one stays unused until multi-unit parts exist.
* Convergence: feedback around a saturating stage makes Newton jump
  between the rails, and gmin and source stepping do not help. A last
  fallback was added: pseudo-transient continuation (every node pulled to
  its previous value by a conductance that shrinks to zero).
* Noise: the adjoint (transposed) system gives the transfer from every
  source at once, one extra solve per frequency; densities are integrated
  as power laws between points. ngspice's own total of the input-referred
  noise depends on its step, so the goldens' totals come from 300 points
  per decade. MOSFET flicker noise follows ngspice's output,
  `KF·Id^AF/(Cox²·W·Leff·f)`; ngspice treats every switch as open in this
  analysis, ours uses its state at the operating point.
* An op-amp's noise density cannot be written to a SPICE deck; the
  exported deck carries a comment instead.
* Monte Carlo: `sim.monte_carlo` repeats op, transient, AC or DC runs on
  copies of the design. Each drawn value depends only on the seed, the
  run number and the quantity's name, so results do not depend on the
  number of threads and adding a part leaves the other draws alone. The
  tolerance is 3 sigma (nothing outside) or a uniform band. The output is
  statistics, histogram, yield, correlation with each part and curve
  bands, not the raw runs.
* 78 commands, 26 examples, 89 goldens; exercises 28–30.

## D48. BSIM3v3 and stored model cards (round 41)
* Which BSIM: BSIM3v3 (`LEVEL` 8 and 49) first. Its equations are fully
  published, public and teaching cards exist for it, and it covers the
  0.8–0.13 µm processes a classroom or an analog design meets. BSIM4 is on
  the roadmap; `LEVEL` 14/54 is refused, never approximated.
* Clean room: written from the published manual; neither Berkeley's nor a
  simulator's C code was read. ngspice was run as a black box over about a
  hundred bias points per card: currents, threshold and charges agree to
  about 1e-12 relative for versions 3.1, 3.2, 3.2.2, 3.2.4 and 3.3 and CAPMOD
  0–3. Version 3.0 did not match (20 µV in the threshold), so it is refused.
* Derivatives are exact (forward-mode `Dual`, shared with level 3), tested
  against finite differences. ngspice's derivatives to the bulk and in
  CAPMOD 3 are approximations up to a few percent off its own charges, so
  the AC golden stays where both agree.
* Junction diodes and RSH resistors are ordinary hidden elements
  (`m1:dbd`, `m1:rd`), so breakdown-free diode code, limiting and noise are
  reused. IJTH is a linear continuation of the diode.
* Refused with "not yet supported": NQS (`NQSMOD`), ACM area models, unknown
  card parameters (a silently ignored one would give wrong numbers). HSPICE
  extras are accepted only at values that change nothing.
* Cards live in the document (`Schematic::mos_models`), like subcircuit
  definitions, and travel with copy/paste. A MOSFET part names one as its
  value and then takes only its size; `vto` and the like belong to the
  model. One part kind serves both, so symbols, footprints and the BOM need
  nothing new. Files that carried a meaningless number as a MOSFET's value
  (it was ignored) now report a missing model.
* Bins (`nch.1`, `nch.2`) are stored as one model; the size picks the bin at
  simulation time, a size outside all bins is an error on the part.
* Limits: 1 MiB per model, 8 MiB together, 256 models.
* The signal chips above a plot now take the colours of their curves (they
  counted hidden signals too).
* 81 commands, 27 examples, 98 goldens; exercise 31.

## D49. Hierarchical sheets (round 42)
* Model: `Schematic::sheets` holds each sheet once by name; a `sheet` part
  (prefix SH, value = the sheet's name) opens it and may be placed any number
  of times. A `sheet_port` on the sheet (value = pin name) is a pin of the
  block; a port turned by 180° is on the block's right side, pins follow the
  ports' order on the sheet. Old files read unchanged (no `sheets` key).
* One flat view for everything: `Schematic::flat()` expands blocks into
  parts called by their path (`SH1.R1`) and local nets (`SH1.MID`), and
  simulation, live run, ERC, BOM, board and export all work on it. Without
  blocks it is the schematic itself, so old designs behave bit for bit as
  before.
* Names across sheets: ground and power ports are the same net everywhere
  (what a supply symbol means on paper too); net labels and wire names belong
  to their sheet. A net that crosses sheets is called by its power port,
  else by its outermost name; port names come last. Behavioural sources read
  `v()` and `i()` names on their own sheet first, then on the sheets around it.
* Editing: schematic commands take an optional `sheet` and then see that
  sheet as the document's schematic, so no command has a second
  implementation. A renamed port keeps the wires of every block, a removed one
  loses them. `make_sheet` compares the net partition before and after and
  refuses rather than change the circuit.
* Limits against hostile files: 256 sheets, depth 16, 10 000 places,
  256 ports, paths of 160 bytes; a sheet that holds itself is refused. Node
  and element names in the solver may be 200 bytes long (64 before).
* Noise shares are grouped by the part a device belongs to
  (`NoiseSpec::parts`), no longer by the text before the first dot.
* Known gaps: every place of a sheet shares values, switch states,
  footprints and programs (a parametrised subcircuit covers differing
  values); SPICE export writes sheets expanded, not as nested `.subckt`s
  (since D53 it does); a
  SPICE subcircuit block has no drawing to open.
* 86 commands, 28 examples, 99 goldens; exercise 32.

## D50. BSIM4 (round 43)
* `LEVEL` 14 and 54, `VERSION` 4.0 to 4.8 (4.8 where a card does not say).
  Written from the published manuals and checked parameter by parameter
  against ngspice 42 as a black box: terminal currents agree to 1e-6
  relative or better (gate tunnelling to 5e-5, the simulator rounds two
  constants), charges to 1e-5 to 1e-3, noise densities to 1e-4, for 27 and
  85 °C, both channels, forward and reversed.
* BSIM3v3 and BSIM4 share the card table (named parameters, bins, selectors)
  and the smooth functions in `bsim.rs`; the solver stamps both through one
  trait (`FourTerminal`: currents into and charges on gate, drain and bulk
  with exact derivatives).
* A transistor becomes hidden elements when it is simulated: the channel, two
  junctions of their own kind (breakdown, trap-assisted tunnelling, three
  capacitances), bias-dependent access resistances (`RDSMOD` 1), the gate
  resistance and five substrate resistances. Only what the card asks for is
  made, so a plain card adds no nodes.
* Where ngspice and the manual differ, the manual wins and the goldens stay
  clear of it: ngspice 42 ignores `KU0` and `KU0WE`; without `PIGCD` its
  versions before 4.7 split the gate current differently; `TOXP` without
  `TOXE` leaves some defaults at the 3 nm oxide; below 4.6 the charges of a
  reversed transistor differ by up to 0.6 %; negative diffusion areas are not
  cut off below 4.6. Two things the manual leaves open follow ngspice: the
  inversion charge of `TNOIMOD` 0 and the bulk charge factor of the unified
  flicker noise (without `KETA`).
* A bin is picked by the width of one finger (`W/NF`), as the model scales;
  ngspice takes the total width unless told otherwise. For `NF` = 1 both agree.
* Refused with "not yet supported": `TRNQSMOD`, `ACNQSMOD`, `TNOIMOD` 1 and 2,
  `MTRLMOD` 1, `RGEOMOD` other than 0, `RBODYMOD` 2, `RGATEMOD` 2 and 3,
  `MOBMOD` above 2, unknown parameters.
* The document stores the level of a model (`MosModelDef::level`), because a
  BSIM4 part takes more parameters than the others. Files of round 41 read
  unchanged. Replacing a model by one that does not take a parameter some part
  sets is refused.
* 86 commands, 29 examples, 109 goldens, 387 tests; exercise 33.

## D51. Buses (round 44)
* A bus is a drawing over nets that connect by name. Its value lists its
  lines: a range `D[0..7]` (`D[7:0]` is read and stored as `D[7..0]`), a list
  `SCK,MOSI,MISO` or both, 128 lines at most, no ground, no name twice. Two
  kinds of component carry it: `bus` (its points in `Component::path`, its ends
  pins `1` and `2`) and `bus_entry` (one pin, one line's name). Both are net
  symbols: no circuit element, not in the BOM, not on the board.
* **Names decide, geometry never does.** An entry is a net label with a
  slanted stroke, so a file whose drawing is a hair off still means the same
  circuit. Where drawing and names disagree ERC warns: `bus_entry_off_bus`,
  `bus_entry_line`, `buses_touch`.
* The one thing a bus adds to the netlist is a wire between two **bus pins**
  (an end of a bus, a sheet port or a sheet block's pin with a bus name). It
  joins all lines: by name if both sides list the same names, else the first
  with the first, so `D[7..0]` on `B[0..7]` reverses the bits. Both sides need
  the same width; a bus pin and an ordinary pin never meet, and such a wire
  takes no label. Each line counts towards the limit of connections, so a
  small hostile file cannot expand into a huge netlist.
* Renaming a bus renames the entries on it and the buses of the same name that
  touch it: same letters keep their numbers, other letters keep the number
  where the new range has it, else the place in the list. The width of a wired
  bus cannot change.
* Moving or turning a bus takes its entries along; removing it leaves them,
  because the circuit has not changed.
* `schematic.connect_bus` picks lines like a person would: the ones called
  like the pins, else the least used. A sheet made of parts on a bus gets one
  bus port when all lines leave the group, else a port per line.
* Known gaps: no value lane (hex) for a bus in the plots, only a switch for
  all its lines; no wire from the middle of a bus (a second bus with the same
  lines does it); SPICE has no buses, so export writes single nets and import
  draws single wires.
* 90 commands, 30 examples; 411 tests; exercise 34.

## D52. Own values of a sheet block (round 45)
* A block may give the parts behind it values of their own. It stores **only
  what differs** from the sheet, in `Component::own`: the part's path below
  the block, and for it the value, waveform, parameters (or "unset here"),
  footprint with its pad map, and program. Everything else keeps following
  the sheet, so a later edit of the sheet still reaches the block.
* What a part *is* may differ, what is *drawn* may not: no extra part, wire,
  net name or other sheet in one place. A block that needs another circuit
  gets another sheet. That keeps one drawing per sheet true for every place.
* Rejected: named sheet parameters with expressions (`{C}`), as SPICE
  subcircuits have. They must be planned in the drawing and put a formula where
  a person expects a value; a `.subckt` block still offers them. They can be
  added later on top, as another source of a part's value.
* **One place** is said by a path (`SH2.C1`), **every place** by the sheet and
  a plain reference (`"sheet": "band", "ref": "C1"`). Before this round a
  path in `set_value` changed every place; that reading is gone, because it
  changed parts the caller had not named.
* With sheets in sheets the outermost block wins, field by field: it is the
  one the reader of the top sheet sees.
* An own value equal to the sheet's is not stored. Own values move with parts
  that `make_sheet` moves, are copied with the block, and go with a removed
  part, a changed kind, or a block switched to another sheet. A stored model
  used only by an own value counts as in use. Files are checked: a path that
  leads nowhere or a value the part cannot take is refused.
* A switch thrown in the live run is thrown in that place alone, like the real
  one.
* The PDF has a page per sheet and one more for each set of values that
  differs, 1000 at most.
* UI: the inspector says whom an edit is for. "Only SH2" lasts from part to
  part until another sheet is shown; "everywhere" is chosen per part, because
  it reaches places that are not on the screen. Own values are underlined, not
  only coloured.
* Known gaps: no formulas in place of values; the raster image of
  `capture.render` shows the sheet, not one place; SPICE export writes sheets
  expanded (nested since D53).
* 92 commands, 31 examples, 110 goldens, 427 tests; exercise 35.

## D53. SPICE export keeps the sheets (round 46)
* Every sheet is written as one `.subckt` and every block as an `X` card, so
  a deck shows what the design shows: one drawing, many places. The rule for
  all of it: **the deck is the simulated circuit**, element by element and
  node by node. Tests check that on the examples and on random designs, and
  ngspice confirmed two decks as goldens.
* Each placed sheet is converted by the simulator's own conversion, but with
  its own nets (`Schematic::levels`, `convert::Wiring`). There is no second
  description of a part that could drift.
* **Ports** of a definition are the pins the sheet draws (a bus pin line by
  line), then the supplies its power ports name, which are one net in the
  whole design, then what expressions elsewhere read.
* A subcircuit's inside cannot be named from beside it in SPICE. A current or
  an inner node read across a sheet is therefore turned into a voltage on a
  port by a source next to it (`b_i_v1`, gain-one `e_…`). A current inside a
  `.subckt` block on a sheet is sensed on the top level by its full name,
  because ngspice knows it nowhere else.
* Nets that a sheet joins inside (pin to pin, pin to ground or to a supply)
  are joined in the sheet around it.
* **Values that differ are parameters.** Places whose cards agree but for
  plain values (R, C, L, a DC source, a parameter of a block) share a
  definition; what differs becomes `params:`, whose default is what the sheet
  says. Another waveform, model parameter or expression is no plain value and
  gives a definition of its own (`band_2`). So do more than 100 differing
  values, where a parameter list helps nobody.
* Foundry (BSIM) cards are written once on the top level, for all bodies.
* `document.export_spice` got `flat` for the expanded deck, whose names are
  those of the results, `path` to write a file, and tells which form came out.
  A sheet with more than 256 pins gives the expanded form, with a comment
  that says why. `document.save` to `.cir` writes the hierarchical one.
* Found on the way and fixed for every deck: `F`/`H` cards that read an
  inductor's current, which ngspice refuses, are `B` sources; two names that
  meet once the type letter is there get a number; `v(u1.mid)` of a block
  written as `xu1` is read as such; importing keeps a net that only an
  expression reads.
* Rejected: hierarchical names in `.global` or a flattening comment per part.
  The first makes every supply name global in the reader's larger deck; the
  second is neither readable nor a hierarchy.
* Known gaps: import opens a `.subckt` as a SPICE subcircuit block, not as a
  sheet (a deck has no drawing); decks name nets `sh1_out` where the program
  says `SH1.OUT`, since a dot means "inside" in SPICE.
* 92 commands, 31 examples, 112 goldens, 441 tests; exercise 36.

## D54. The board as one IPC-2581 file (round 47)
* **IPC-2581, not ODB++.** Both carry a whole board. IPC-2581 is an open
  standard whose XML schema the IPC publishes, so a file can be checked
  against the official definition. ODB++ belongs to one vendor and its
  specification comes with that vendor's terms.
* `pcb.export_ipc2581` (93 commands) writes revision C: stackup, copper with
  nets, solder mask, paste, silkscreen, holes, padstacks, packages, part
  positions, netlist and parts list. Lengths are exact millimetres: a whole
  number of nanometres needs six decimals and gets no more.
* The writer (`pcb-geom/src/ipc2581.rs`) reads the same board functions as the
  Gerber writer, so the two cannot drift. `scripts/check-ipc2581.py` checks
  from outside: the official schema with its keys and references, every layer
  against the Gerber package pixel by pixel (drawn by pygerber), the holes
  against the drill file, and each package pin against its copper pad.
  All 31 example boards pass, each also with parts turned and on the bottom,
  and a surface-mount board.
* **Turn, then mirror.** The file turns a component first and mirrors it then;
  our boards mirror first. The angle of a part on the bottom is therefore
  written backwards. The standard's wording was not enough to be sure, so the
  consortium's public test cases were measured: all 2672 pins of bottom parts
  at 90 or 270 degrees agree.
* Layers all have positive polarity, solder mask openings included, as in
  those test cases. Pours are contours with cutouts, so nothing has to be
  cleared in order as in Gerber.
* Net `0` is called `GND`. Copper of a net that no pad is on keeps its shape
  but has no net name: the file's netlist cannot hold a net without pins.
* **A source is a connector** in the parts list, because that is what is
  soldered to the board. A part's order name is made from its kind, value,
  parameters and footprint, since the design holds no manufacturer numbers.
* The engine has no clock (rule 4), so the caller gives the date; the UI gives
  the computer's time in UTC, and without one the file says 1980-01-01, as the
  ZIP does.
* The command compares the board with the schematic and warns when it is
  behind (`outdated`), because the parts list follows the schematic.
* Found on the way: the command schema check ignored `minLength`; the board
  check did not look at the stackup.
* Known gaps: tolerances are written as 0; no surface finish, mask colour or
  manufacturer numbers; no `PhyNet` test points; no reduced files for a
  fabricator alone; no import. Gerber packages still have no paste layers.
* 93 commands, 31 examples, 112 goldens, 453 tests; exercise 37.

## D55. STM32F103C8 with a Cortex-M3 core (round 48)
* **This chip first.** The STM32F103C8 of the "Blue Pill" board is the most
  common Cortex-M in teaching, its manuals are public, and the Cortex-M3 has
  no floating point. It is split over rounds: core, clocks, GPIO and
  interrupts now; timers, USART and ADC next; then a part on the schematic.
* `chip` is a parameter of the existing `mcu.*` commands, not a second set of
  commands (still 93). Left out, it is the ATmega328P, so older scripts keep
  working. The state has each chip's own fields.
* **The core is separate from the chip**: `cortex_m::Core` reaches memory and
  interrupt lines through the `System` trait only. A test system in the
  cross-check scripts uses the same door.
* **An assembler of our own** in ARM's unified syntax with GNU directives,
  since that is how STM32 material is written. It gives the same bytes as
  LLVM for the test file; `disassemble` output assembles back to the same
  program, so an opened HEX file can be stepped by line.
* **Errors a beginner makes are said, not imitated.** A missing peripheral
  clock is a note in the state; a clock above the limits, missing wait
  states, a bad address or an undefined instruction stop the program with the
  reason. The real chip would fail silently or enter HardFault.
* An unmodelled peripheral stops the program when it is used and names
  itself, as on the ATmega328P (rule 3).
* Checks (`scripts/cortexm-crosscheck/`): every encoding decoded and encoded
  back; disassembly and `syntax.s` against LLVM; about 40 million random
  instructions and 920,000 exceptions against microsim-arm, run as a black
  box; a Rust program built for `thumbv7m-none-eabi` gives the numbers it
  gives on the host. GPL tools (QEMU, Unicorn, Keystone, GNU as) were neither
  run nor read.
* A HEX file selects its chip by its addresses (flash at 0x08000000).
* Known gaps: cycle counts follow the manual's table for memory without wait
  states and were not measured on a real chip, so code at 72 MHz runs faster
  here than on the board; no fault handlers; no timers, USART, ADC, SPI, I2C,
  DMA, watchdogs, stop/standby, flash writing; the chip is not a part on the
  schematic yet; no ELF loader.
* Found on the way: deeply nested parentheses overflowed the stack in the AVR
  assembler; both assemblers now have a limit and a test.
* 93 commands, 31 examples, 112 goldens, 492 tests; exercise 38.

## D56. Timers, USARTs and ADCs of the STM32F103 (round 49)
* **Events, not ticks.** A peripheral is brought to a time (`sync`) and says
  when it next does something (`next_event`), so a sleeping chip skips to the
  next event: a second of 72 MHz with four PWM timers takes 0.1 s here when
  the core sleeps. When it is busy the core sets the pace (about 20 million
  instructions a second, half real time at 72 MHz) and the timers add about
  a tenth. Everything is counted in processor cycles; a test compares the pins of a
  sleeping program with those of a busy one.
* **Pins are the only way out and in.** A PWM wave reaches a pin only as the
  chip lets it: clock on, pin set to alternate function, remap, and on TIM1
  the main output. USART frames are bits on the TX pin, and the receiver
  samples the RX pin; the terminal is wired to that line. So a wave can clock
  another timer, and a wrong baud rate gives wrong bytes.
* A timer wired to itself cannot loop forever: triggers are handed on at most
  16 times for each event.
* **The serial monitor belongs to the first USART the program turns on**,
  and text sent before that waits for it. Any other port has its number.
* **Slips are said**, as in D55: a wave that does not reach its pin says why
  (`blocked`); a TX pin left as an input, a converter that was not
  calibrated, `SWSTART` without its trigger choice are notes. Settings that
  cannot work stop the program: no baud rate, an ADC clock above 14 MHz, an
  ADC channel without a pin on this package.
* The auto-reload register starts at 0xFFFF, as on the chip (older editions
  of the reference manual say 0).
* Checks: tests against the manual's formulas; every address, field,
  interrupt number and pin against the chip description in stm32-metapac; a
  program written with stm32f1xx-hal, which knows the chip and not our model,
  measures known signals correctly (`scripts/cortexm-crosscheck/`).
* An answer of `mcu.*` holds 1000 pin changes; those left out are now counted
  in `changes_dropped`.
* Known gaps: DMA requests, dual ADC modes, OCxREF clear, commutation, LIN,
  IrDA, smartcard, half-duplex, RTS/CTS and mute mode are refused by name.
  Conversions have no noise or error, and the source's resistance does not
  matter. The dead zones a few clocks long inside the chip (synchronizers)
  are not all modelled. Nothing was measured on a real chip.
* 93 commands, 31 examples, 112 goldens, 528 tests; exercise 39.

## D57. The Blue Pill as a part of the circuit (round 50)
* `blue_pill` is a part like `arduino_uno` (D46), and both are one piece of
  code: `engine::boards` (was `uno`) holds a table for each board (its pins,
  supplies, resistances, limits, LED), and `mcu.flash`, `mcu.read_program`,
  `mcu.serial_send` and the simulations take either. No new command.
* **Time.** The STM32 changes its clock while it runs, so a board keeps the
  time and the cycle of the last change of speed instead of multiplying by a
  constant. A test runs the clock example (8 to 72 MHz) in a circuit and
  alone: the pin changes agree within 20 ns.
* **Pins** are resistances as on the Uno, with the datasheet's values: 50 ohm
  for an output (0.4 V at 8 mA), 40 kohm for a pull up or down. The 3.3 V
  supply is ideal; the 5 V pin comes from USB.
* **The receiver reads the wire.** A USART takes its bits from the RX pin, so
  two boards talk over a wire, unlike the Uno, whose text comes only from the
  serial monitor.
* **5 V on a 3.3 V chip is the mistake to teach**, so each pin knows its
  limit (3.6 V, or 5.5 V where the datasheet says FT). A voltage beyond it is
  reported once with the farthest value (`beyond`) and shown in red in the
  inspector. The chip is not destroyed: the simulation goes on.
* The program's slips (`notes`, D55) are shown at the board too.
* On the microcontroller tab the load button offers the boards that carry the
  chip chosen there; opening a board's program chooses its chip. A HEX file
  for the other chip is refused by its addresses.
* The footprint `BLUE-PILL` has the two rows of 20 pins. Row order from a
  public pin table of the board, size from its published dimensions. One
  corner pin is GND on some boards and the USB's 5 V on others, so its pad
  gets no net.
* Known gaps: no program in `.op`, `.dc`, `.ac`, noise and SPICE export; no
  RESET, VBAT, PB2 (BOOT1) or debug pins; no current limits (PC13 to PC15
  take 3 mA only); the board LED does not load PC13; a pull is not a real
  transistor; a live run slows down when a program keeps 72 MHz busy.
  Nothing was measured on a real board.
* 93 commands, 32 examples, 112 goldens, 539 tests; exercise 40.

## D58. Distortion analysis (round 51)
* `sim.run_fourier` and `.four` give the harmonics and the total harmonic
  distortion (THD) of one period. Three things differ from the classic card:
* **The program waits for the steady state.** `.four` looks at the last
  period of the `.tran`, so a stop time that is too short gives a wrong
  figure without a word. Here the transient runs one period after the other
  until the waveform changes by less than 1e-5 of its peak-to-peak value and
  the change still to come, judged from the last two changes, is below 1e-3
  of it (at most 500 periods, then `settled` is false and the UI says so).
  A deck with `.four` keeps the SPICE meaning: the last period of its
  `.tran`; so do `tstop` and `periods`.
* **No grid.** Between the solver's points the curve is a parabola (a
  straight line where neighbouring bends disagree, as at a pulse edge), and
  its Fourier integral is taken exactly. Sampling on a grid, as ngspice does
  with 200 points and lines between them, has an error that looks like
  distortion. The step limit is a 1000th of the period, or 40 points of the
  highest harmonic, with `reltol` 1e-5.
* **THD counts the harmonics asked for** (2 to 9 by default, as SPICE) and is
  a ratio in the JSON, a percentage in the UI and in `sim.step`. Without a
  fundamental it is null, not infinite.
* The fundamental comes from the sources: the lowest frequency of the sine
  and pulse sources if the others are its multiples, otherwise it is asked for.
* `sim.step` takes `sim.run_fourier` and returns `thd(v(out))` against the
  value. Its `param` may now be a number of a source's waveform (`amplitude`,
  `freq` ...), for every analysis: distortion against the amplitude is the
  usual curve of an amplifier.
* Goldens are made with ngspice's `fourier` on a 20 000 point grid; every
  harmonic is compared as a vector. Three agree within 1.3e-6 of the
  fundamental. `four_pulse_rlc` has 4e-5: near its resonance the trapezoidal
  rule's frequency error shows, and falls with the step.
* Known gaps: one fundamental only, so no intermodulation and no `.disto`; no
  Monte Carlo of the THD; no pin currents of boards; THD values below about
  1e-7 are the arithmetic's own; a circuit that settles slowly is simulated
  period by period, and the window does not answer meanwhile (no shooting
  method).
* 94 commands, 33 examples, 116 goldens, 557 tests; exercise 41.

## D59. Measurement scripts (round 52)
* A measurement script is SPICE: analysis cards and `.meas` statements in one
  text (`sim.measure`). No new scripting language: an engineer already knows
  the cards, decks of other tools bring them along, and a script cannot loop
  forever or touch a file.
* Four additions to the classic card make it a test of a data sheet:
  expressions of parameters **and earlier results**, also of another
  analysis; expressions of signals (`par('v(a)*i(v1)')`); `LOW=`/`HIGH=`
  limits, so that a script passes or fails; `.meas four`, `noise` and `op`.
* A statement belongs to the nearest analysis card of its kind above it,
  else to the first one below it, else to the session's last result.
* What a result means where tools differ:
  * A crossing counts when the level is *reached*. Starting on the level or
    leaving it does not count.
  * In `ac`, `v(out)` is the magnitude and `vp` a continuous phase in
    degrees. ngspice reads the real part and radians.
  * Between points the curve is a line, in `ac` and `noise` over the
    logarithm of the frequency; integrals of it are exact, and the ends of a
    `FROM=`/`TO=` window are interpolated. ngspice moves them to points.
  * Falling DC sweeps work like rising ones.
  * `.four` without a `.tran` waits for the steady state (D58). When it was
    not reached the measurements fail instead of giving a wrong number.
* Every result carries the points it was read from (`marks`), which the UI
  draws on the curve. A `PARAM` result takes over the points of the results
  it is computed from.
* The script is stored in the document (`sim.set_measure_script`, undoable).
  A script with an error is not stored; the UI keeps it in the editor.
* `sim.step` and `sim.monte_carlo` run a script as their analysis. The yield
  is given per measurement and for all limits together.
* Input is hostile: 64 KiB of text, 256 measurements, 16 analyses and a work
  budget for the evaluation.
* Goldens: six decks run by ngspice's own `.meas`. Batch mode evaluates only
  the statements of the last analysis, so transient and AC decks are
  separate. The filter's step response agrees within 1.1e-5, its corner
  frequency within 1.3e-6.
* Known gaps: scripts are not written to SPICE decks; no `.step` inside a
  script (`sim.step` does it); the UI can draw only the last run of each
  kind of analysis; error details are English.
* 96 commands, 34 examples, 122 goldens, 582 tests; exercise 42.

## D60. Simulations beside the window (round 53)
* The UI runs analysis commands as an `engine::job::Job`: the same registry
  call on a copy of the session in a thread. The document stays with the
  window, so editing, plots and the board go on working. The result comes
  back only if the circuit is still the same; an edit of the circuit ends the
  run (board edits do not, as with stored results, see D41).
* `spice_core::RunControl` carries the stop request and the progress. It
  travels with the `Circuit` instead of being a parameter of every analysis,
  because every analysis, sweep and Monte Carlo run already hands the circuit
  (and its copies) down to the solver. It takes no part in equality,
  serialisation or the mathematics: a watched run gives the same bits
  (tested). The solver looks at it before every Newton iteration.
* A stopped command fails with the error code `stopped` and leaves no
  result. Showing the part of the curve that was done is left for later.
* Progress is the simulated time, the point of a sweep, or the number of
  finished Monte Carlo runs; sweeps and scripts share it out by part. The
  distortion analysis cannot know how many periods it needs, so it reports
  none rather than a wrong one.
* One run at a time. A new one replaces the old one; the same command again
  while it runs changes nothing (an impatient second F5 loses no work).
* A run shorter than 30 ms ends within the frame that started it, and the
  progress panel shows after 0.25 s, so short runs look as before.
* Live simulation stays in the frame loop, since each frame needs its
  answer. `sim.live_advance` takes `max_steps`, a budget of solver steps, not
  of time, so that the command stays deterministic; the UI sets the budget
  from the time the last segment took. A circuit too fast for the set speed
  falls behind, and the status bar says by how much.
* Plots draw the first, lowest, highest and last point of every pixel column
  instead of every n-th point: a long curve keeps its peaks, and drawing it
  no longer copies all points per frame.
* The browser has no threads without cross-origin isolation, which GitHub
  Pages cannot set: there the run says so on the screen and then holds the
  window up as before. A web worker with a second copy of the program could
  change that.
* `web-time` (MIT/Apache-2.0, already a dependency of winit) is the clock
  that also works in the browser.
* Known gaps: no partial result of a stopped run; the browser; the
  autorouter still runs in the window; no cancelling over MCP.
* 96 commands, 34 examples, 122 goldens, 603 tests; exercise 43.

## D61. Error explanations in the language of the interface (round 54)
* The core crates keep writing their messages in English, and CLI, scripts and
  MCP get exactly that text: agents and scripts must not depend on a language
  setting. The UI translates the finished text (`cc_i18n::Catalog::explain`).
* The translator recognises the template a text was made from
  (`pin {1} is not connected`) and writes the same values into the Turkish
  sentence, again for an explanation inside an explanation. The alternative, a
  key and arguments in every error of six crates, would have changed about
  1200 places and every error type for the same result, and messages of
  libraries and the operating system would still have come as text.
* Of several templates that fit, the one that explains most of the text wins,
  then the one with the outer context. Text nobody has translated stays as it
  is. Length, depth and work are bounded, since a message can hold parts of
  hostile input.
* `cargo xtask messages` reads the string literals of the core crates and fails
  if one that reads like an explanation has no translation, or if a
  translation has no message any more. Prose that is no explanation is listed in
  `xtask/not-messages.txt`; templates marked `ext:` are texts of libraries or
  put together from pieces, which no literal shows.
* `EngineError::detail` leaves out the category that the log line names in its
  brackets already.
* Lines already in the output panel keep the language they were written in.
* Known gaps: footprint descriptions in the CSV and PDF bill of materials stay
  English; an `ext:` text of a new library version falls back to English
  without notice.
* 96 commands, 34 examples, 122 goldens; exercise 44.
