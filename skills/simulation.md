# CircuitCraft: simulation reference

* `sim.run_op` — DC operating point. Capacitors are open, inductors shorted.
  Returns `node_voltages` (by net name) and `branch_currents` (voltage
  sources and inductors; positive = current entering the `1` pin).
* `sim.run_tran {"tstop": s, "tstep": s, "method": "trapezoidal"}` — transient
  from the operating point. `tstep` is the output step and the largest
  internal step; the error control adds smaller steps where signals bend
  (`"reltol": 1e-5` for more accuracy, default 1e-3), and source corners
  (pulse edges) are always hit exactly. Output is decimated to `max_points`
  (default 2000); the full-resolution result stays in the session for
  `probe_signals` and `screenshot`.
* Initial conditions: `schematic.set_value {"ref": "C1", "params": {"ic": 5}}`
  (capacitor volts; inductor amperes), then `sim.run_tran {"tstop": s,
  "uic": true}` skips the operating point and starts from them (SPICE `uic`).
  `"ic": {"out": 2}` sets net voltages (SPICE `.ic`): without `uic` they hold
  the nets during the operating point, with `uic` they give capacitors that
  have no `ic` their starting voltage. Without `uic`, component `ic` is ignored.
* `sim.run_dc {"source": "V1", "start": 0, "stop": 5, "step": 0.1}` — DC
  sweep of one independent source; `"source": "temp"` sweeps the circuit
  temperature in °C instead (SPICE `.dc temp`).
* Temperature: every analysis takes `"temp"` (°C, default 27, as SPICE
  `.temp`; -200..600). Part values are given at 27 °C. Resistors take
  `{"tc1": 3.9e-3, "tc2": 0}` (R·(1 + tc1·ΔT + tc2·ΔT²)); diodes/LEDs take
  `xti` (default 3) and `eg` (eV, default 1.11) for the SPICE `IS(T)` law.
* `sim.run_ac {"fstart": 1, "fstop": 1e6, "sweep": "dec", "points": 20}` —
  small-signal response around the operating point. Give at least one source
  an excitation first: `schematic.set_value {"ref": "V1", "params": {"ac_mag": 1}}`.
  Output is `mag_db` and `phase_deg` per signal. `probe_signals
  {"analysis": "ac"}` summarises gain, peak and the -3 dB frequency.
* Diodes: `{"kind": "diode", "params": {"is": 1e-14, "n": 1}}`; pin 1 is the
  anode. Optional SPICE junction parameters: `rs` (Ω series resistance),
  `cjo` (F), `vj` (V, default 1), `m` (default 0.5), `fc` (default 0.5) for
  the depletion capacitance and `tt` (s) for stored charge (reverse
  recovery). With `cjo` the junction temperature law also moves `vj`/`cjo`.
  The series resistance uses a hidden internal node; results never list it.
  Reverse breakdown: `bv` (V) and `ibv` (A at -bv, default 1 mA). The
  `zener` part kind is a diode with `bv` 5.1 V by default; put its cathode
  (pin 2) on the regulated net. Its current `i(d1)` is negative in breakdown.
* Bipolar transistors: `{"kind": "npn"}` / `{"kind": "pnp"}`, pins named
  `C`, `B`, `E` (`"Q1.B"`). Gummel-Poon parameters use their SPICE names
  (`is`, `bf`, `vaf`, `ikf`, `br`, `rb`, `cje`, `cjc`, `tf`, `tr`, …; see the
  `params` schema); `vaf`/`var`/`ikf`/`ikr` = 0 means infinite. The parts
  default to a generic small-signal device (BF 200, VAF 100 V for NPN; BF
  150, VAF 80 V for PNP). Results report terminal currents `ic(q1)`,
  `ib(q1)`, `ie(q1)`, positive *into* the terminal (so `ie = -(ic + ib)`,
  negative for a conducting NPN). Example: `ce_amplifier`.
* MOSFETs: `{"kind": "nmos"}` / `{"kind": "pmos"}`, SPICE level 1 or 3, pins
  `D`, `G`, `S` with the bulk tied to the source. Parameters use SPICE
  names (`vto`, `kp`, `lambda`, `gamma`, `phi`, `tox`, `cgso`, `cgdo`, …)
  plus the geometry `w`, `l` (m) and `ad`, `as` (m²); `kp` = 0 derives it
  from `u0` and `tox`, `tox` = 0 drops the gate-oxide capacitance. Part
  defaults: NMOS VTO 0.8 V, KP 100 µA/V², W 10 µm, L 1 µm; PMOS VTO
  −0.8 V, KP 40 µA/V², W 25 µm. The drain current `id(m1)` is positive
  *into* the drain (negative for a conducting PMOS). Example:
  `cmos_inverter`. `{"kind": "nmos4"}` / `{"kind": "pmos4"}` add the
  bulk as pin `B` (wire it: an open bulk is an error); `M d g s b` cards
  whose bulk is not the source import as these parts. Example:
  `mos_body_effect` (VG = 3 V: v(s1) 1.645 V bulk on source, v(s2)
  1.433 V bulk on ground). `"level": 3` switches a part to the level-3
  short-channel model: `theta`, `eta`, `kappa` (default 0.2), `vmax`
  (m/s), `delta`, `nfs` (cm⁻²), `xj` (m), `nsub` (cm⁻³); `lambda` only
  acts at level 1, `tox` 0 means 100 nm at level 3. `rsh` (Ω/square) with
  `nrd`/`nrs` (default 1) adds series resistance where `rd`/`rs` are 0.
  `.model … NMOS(LEVEL=3 …)` cards import; with `NSUB` they must give
  `VTO` and `PHI`. Level-3 AC uses exact derivatives (ngspice's are
  approximate, so AC gains can differ by a few %). Example:
  `mos_short_channel` (VG = 3 V, VD = 5 V: id(M1) 2.662 mA at level 1,
  id(M2) 1.685 mA at level 3).
* Foundry MOSFET models: `schematic.define_mosfet_model {"text": ".model n035
  NMOS(LEVEL=49 VERSION=3.3 …) …"}` stores every NMOS/PMOS card of the text
  in the document: BSIM3v3 (`LEVEL` 8 or 49, `VERSION` 3.1 to 3.3),
  BSIM4 (`LEVEL` 14 or 54, `VERSION` 4.0 to 4.8), level 1 or 3, with the `.param`/`.func` cards it uses. Bins `nch.1`, `nch.2` … are one
  model `nch`; the size picks the bin. A MOSFET part uses a model by naming
  it as its value: `{"kind": "nmos4", "value": "n035", "params": {"w": 3.5e-6,
  "l": 0.35e-6}}`. It then takes only `w`, `l`, `ad`, `as`, `pd`, `ps`, `nrd`,
  `nrs` and `m` (parallel transistors); `schematic.set_value` with `"value":
  ""` goes back to the part's own parameters (give parameters the new choice
  does not take as `null` in the same call). Set `ad`/`as`/`pd`/`ps` when
  junction capacitance matters: they default to 0.
  `schematic.list_mosfet_models` and `schematic.remove_mosfet_model` manage
  them; decks with BSIM3 and BSIM4 cards import and export. Our small-signal
  derivatives are exact, ngspice's bulk terms approximate (AC results can
  differ by up to a few %; DC and transient agree). Example: `mos_model_card`
  (VG = VD = 3.3 V, W/L = 10: 2.081 mA at L = 0.35 µm, 3.982 mA at 3.5 µm).
* BSIM4 (processes below about 0.13 µm) adds gate tunnelling (`IGCMOD`,
  `IGBMOD`), gate-induced drain leakage, stress and well-edge shifts, gate and
  substrate resistance (`RGATEMOD` 1, `RBODYMOD` 1) and `RDSMOD` 1. Its parts
  also take `nf` (fingers; `w` is their total width), `geomod`, `min`, `sa`,
  `sb`, `sd`, `sc` or `sca`/`scb`/`scc`, `delvto` and `mulu0`; what is left out
  of `ad` … `nrs` follows from the layout. A bin is picked by `w/nf`. Refused:
  `TRNQSMOD`, `ACNQSMOD`, `TNOIMOD` 1, `MTRLMOD` 1, `RGEOMOD` other than 0,
  `RBODYMOD` 2, `RGATEMOD` 2 and 3. ngspice 42 ignores `KU0` and `KU0WE`; we
  follow the manual. Example: `mos_leakage` (W = 1 µm, VD = 1.2 V: id(M1) at
  L = 60 nm 1.35 nA at VG = 0 and 639 µA at 1.2 V; M2 at 240 nm 0.46 nA and
  216 µA).
* Subcircuits (vendor macro models): `schematic.define_subcircuit
  {"text": ".subckt opamp1 inp inn out ... .ends"}` stores the model text
  (with the `.model` and nested `.subckt` cards it uses) in the document
  and returns its `name` and `pins` (the `.subckt` ports, in order); give
  `"name"` when the text has several top-level definitions. Place it with
  `schematic.add_component {"kind": "subcircuit", "value": "opamp1"}`; its
  pins are `"X1.inp"` etc. `schematic.list_subcircuits` lists the models,
  `schematic.remove_subcircuit` deletes an unused one, and redefining a
  used model must keep its pins and the parameters blocks set. The
  hierarchy is flattened for simulation: nodes inside block X1 are
  `v(x1.n1)`, devices `i(x1.r1)`; an unwired block pin is its own node
  `x1.<pin>`. Not yet supported in model text: `.subckt` nested inside a
  definition, `.include`/`.lib` (model text has no folder). Example:
  `opamp_bandwidth` (gain 11, -3 dB near 89.5 kHz).
* Parameters: model texts and decks may use `.param a=1k b={a*2}`,
  `.subckt name ports PARAMS: fc=1k r=10k` and `{expr}` / `'expr'`
  values (numbers with suffixes, `+ - * / ^ **`, comparisons, `&& || !`,
  `c ? a : b`, `abs sqrt exp ln log(=ln) log10 sin cos tan asin acos atan
  sinh cosh tanh floor ceil int sgn pow pwr(=|x|^y) min max` of two
  values, `pi`). `schematic.define_subcircuit` and
  `schematic.list_subcircuits` report a model's `params` with their
  default text; set a block's values with `schematic.set_value {"ref":
  "X2", "params": {"fc": 10e3}}` (`null` restores the default). An
  instance value replaces the default and defaults may use it; inner
  levels see the parameters of the level that placed them. Example:
  `param_lowpass`.
* Behavioural sources (in a block's model text): `B1 out 0 V=k*v(x)*v(y)`
  or `I=expr` (the current flows from n+ through the source to n-),
  `E1 n+ n- VALUE={expr}`, `G1 n+ n- VALUE={expr}` (or `CUR=`), and
  `POLY(n)` on E/G (n node pairs) and F/H (n source names) with SPICE
  coefficient order. Expressions read `v(a)`, `v(a,b)`, `i(vsource)`,
  `time`, `temper`, parameters, `u(x)`, `uramp(x)` and `.func name(args)
  {body}` user functions. Powers follow ngspice: `x^y` is `|x|^y`; in B
  sources `pow` is `|x|^y` and `pwr` keeps the sign (in parameters the
  other way round). AC linearises them at the operating point. Example:
  `am_modulator` (envelope 0.5 V to 1.5 V).
* Behavioural parts in the schematic: `{"kind": "behavioural_voltage",
  "value": "2*tanh(3*v(f))"}` or `behavioural_current` (pins 1/2; current
  from pin 1 through the part to pin 2). `v()` names nets, so name the
  nets you use: `schematic.label_wire {"a": "R1.2", "b": "C1.1", "net":
  "f"}` (null for an automatic name). A net that only a `v()` reads is
  not connected: give the source driving it a load. Imported decks turn
  B, POLY and F/H sources into these parts. Example: `soft_limiter`.
* Current sources push their current from pin 1 through the source
  into the net on pin 2 (SPICE `I n+ n-`). Nonlinear circuits are solved with Newton-Raphson; if an analysis
  reports "no convergence", say so instead of guessing.
* Signals are named `v(<net>)` and `i(<ref>)`, lower case. Label nets with the
  `net` parameter of `schematic.connect` so names are meaningful.
* Source waveforms (`source` parameter): `{"type":"dc","value":5}`,
  `{"type":"pulse","v1":0,"v2":5,"delay":0,"rise":1e-9,"fall":1e-9,"width":1e-3,"period":2e-3}`,
  `{"type":"sine","offset":0,"amplitude":1,"freq":1000,"delay":0,"damping":0}`.
* Values accept engineering suffixes: `4.7k`, `100n`, `2meg`, `10u`.
* Results are deterministic: the same design and parameters always give the
  same numbers.
* Model files: a deck opened with `document.open {"path": ".../deck.cir"}`
  may use `.include file` and `.lib file section` (sections are `.lib
  name` ... `.endl`); paths are relative to the including file and must
  stay inside the deck's folder. Pasted netlists (`document.import_spice`)
  cannot include files. Errors name the file and line
  (`netlist line 4: models/x.lib line 2: ...`). Example deck:
  `examples/spice/zener_corners/regulator.cir` (typ 5.204 V, heavy 3.826 V).
* Parameter sweeps: `sim.step {"ref": "C1", "values": [1e-7, 1e-6],
  "analysis": "sim.run_tran", "params": {"tstop": 0.005}, "signals":
  ["v(out)"]}` runs the analysis once per value (1..=32) on a copy of the
  design and returns `v(out) #1 C1=100n`, `v(out) #2 C1=1u` (also in the
  plots). `"param": "bf"` steps a parameter instead of the value;
  `"ref": "temp"` steps the temperature; with `sim.run_op` the signals
  come back against the values like a DC sweep. `sim.run_dc` and `.dc`
  also sweep a resistor: `{"source": "R2", "start": 1e3, ...}`.
* Noise: `sim.run_noise {"output": "v(out)", "input": "V1", "fstart": 1,
  "fstop": 1e6}` returns the output density `onoise` (V/√Hz), the same
  referred to the input `inoise`, RMS totals over the sweep and each
  part's `share` of the noise power, loudest first. Resistors, diodes,
  transistors, switches and `opamp_real` are noisy; `kf`/`af` add 1/f
  noise. Decks may hold `.noise v(out) V1 dec 20 1 1meg`. Example:
  `noise_preamp`.
* Distortion: `sim.run_fourier {"signals": ["v(out)"]}` runs a transient
  until the waveforms repeat and returns, per signal, the mean `dc`, the
  `harmonics` (peak `magnitude`, `relative` to the fundamental, `phase_deg`)
  and `thd` as a ratio (0.01 = 1 %). `freq` comes from the sine and pulse
  sources unless given; `harmonics` is the highest one counted (default 9).
  Look at `settled`: false means the waveform was still changing after
  `max_periods` (default 500). `periods` or `tstop` choose a period instead
  of waiting. Decks may hold `.four 1k v(out)` with a `.tran`: the last
  period of the `.tran` is analysed. THD against the amplitude: `sim.step
  {"ref": "V1", "param": "amplitude", "values": [0.5, 1, 2], "analysis":
  "sim.run_fourier", "signals": ["v(out)"]}` returns `thd(v(out))` in %
  (`param` may be any number of the source's waveform). Example:
  `class_ab_stage`.
* Measurements: `sim.measure {"script": "…"}` runs the analysis cards of a
  script and evaluates its SPICE `.meas` statements in one call. Prefer it to
  reading curves yourself. It returns `passed`, `failed` (names) and
  `results` (`value`, `unit`, `low`, `high`, `ok`, `error`, `marks`).

  ```
  .tran 2u 5m
  .meas tran final FIND v(out) AT=4.5m LOW=0.99 HIGH=1.01
  .meas tran top MAX v(out)
  .meas tran overshoot PARAM='100*(top-final)/final' HIGH=5
  .meas tran rise TRIG v(out) VAL='0.1*final' RISE=1 TARG v(out) VAL='0.9*final' RISE=1
  .meas tran p_in AVG par('-v(in)*i(v1)')
  .ac dec 50 10 100k
  .meas ac corner WHEN vdb(out)=-3.0103 FALL=1 LOW=1k HIGH=1.2k
  .meas ac margin FIND par('180+vp(out)') WHEN vdb(out)=0 FALL=1
  .four 1k v(out)
  .meas four distortion FIND thd(v(out)) HIGH=1
  ```

  Statements: `TRIG … TARG …`, `WHEN`, `FIND … AT=|WHEN …`, `DERIV`,
  `AVG RMS MIN MAX PP INTEG MIN_AT MAX_AT` (with `FROM=`/`TO=`), `PARAM=`.
  Events take `RISE=`, `FALL=` or `CROSS=` with a number or `LAST`, and
  `TD=`. Any value may be an expression of parameters and earlier results,
  also of another analysis. `LOW=`/`HIGH=` make a statement a test. In
  `.meas ac`, `v(out)` is the magnitude, `vdb` decibels, `vp` degrees. A
  statement belongs to the analysis card of its kind above it; without a
  card it reads the last result of the session. `sim.set_measure_script`
  keeps a script with the design, then `sim.measure {}` runs it. `sim.step`
  and `sim.monte_carlo` take `"analysis": "sim.measure"` with measurement
  names as `signals`: a curve of a result against a part's value, or the
  yield against the script's limits (top-level `yield`: all limits at once).
  Decks with `.meas` keep them as the document's script. Command line:
  `circuitcraft-cli measure --doc FILE` exits with 1 when a limit is not met.
  Example: `filter_spec`.
* Tolerances: give parts a `tol` parameter (%), then `sim.monte_carlo
  {"analysis": "sim.run_ac", "params": {"fstart": 10, "fstop": 1e5},
  "signals": ["v(out)"], "runs": 500, "measures": [{"signal": "v(out)",
  "what": "bandwidth", "low": 1050, "high": 1200}]}` returns mean, sigma,
  percentiles, histogram, `yield` and the `sensitivity` to each part.
  `tolerance` gives a default per kind, `vary` adds others (`{"ref": "U1",
  "param": "vos", "abs": 5e-3}`). gaussian (default) counts the tolerance
  as 3 sigma, uniform is harsher. The same `seed` repeats the same runs.
  Example: `tolerance_filter`.
* Not yet supported: `.disto` and intermodulation, single-pin net labels, `.step` cards (use
  `sim.step`), MOSFET level 2, BSIM3 version 3.0 and BSIM-SOI, sidewall junctions of level 1 and 3 (`PD`/`PS`), BJT substrate/area/`IRB`/`XTF`, breakdown temperature coefficient (`TCV`), MCU co-simulation over MCP.

## Teaching examples and currents

* `document.list_examples` lists the built-in examples; `document.load_example`
  returns a `suggested_analysis` (`command` + `params`) you can run as is.
* `.op` and `.dc` report `i(r1)`, `i(d1)` … for resistors and diodes as the
  current from pin 1 to pin 2 (anode to cathode). Source currents `i(v1)`
  keep the SPICE sign (negative when the source delivers power).
* `.tran` also reports resistor, capacitor and diode currents (`i(c1)` is
  the capacitor current from its integration companion), checked against
  ngspice `@dev[i]`. `.ac` reports node voltages and branch currents only.

## Diagnosing failures

Errors may carry `hint: {id, subject}` for common mistakes: `empty_circuit`,
`no_ground`, `unconnected_pin` (subject `R1.2`), `missing_value`,
`bad_value` (subject = the text), `floating` (subject = `v(net)`/`i(dev)`
near the singular matrix entry), `no_convergence`. Fix the cause named by
the id rather than parsing the English message.

## Controlled sources and SPICE decks

* Parts `opamp` (pins 1 = +in, 2 = -in, 3 = out; param `gain`, default 1e5),
  `opamp_real` (pins 1, 2, 3, `V+`, `V-`; its value names a type: LM741,
  LM358, TL072, NE5532 or MCP6002; params `gbw` `sr` `vos` `ib` `voh`
  `vol` `isc` `iq` `en` … override the typical figures) when bandwidth,
  slew rate, output swing, offset, supply current or noise matter,
  `vcvs` / `vccs` (pins 1/2 output, 3/4 control; value = gain or gm).
* `document.export_spice` returns the deck of the circuit CircuitCraft
  simulates. A design with sheets (`hierarchical: true`) has one `.subckt`
  per sheet and an `X` card per block; values a block has of its own are
  `params:`, whose defaults are the sheet's. Part `SH1.R1` is `r1` in `xsh1`.
  `{"flat": true}` writes every part on the top level under the name the
  results use (`rsh1.r1`); `"path"` also writes a file. Importing a deck gives
  `.subckt`s as subcircuit blocks, not as sheets.
  `document.import_spice` accepts R C L V I D E G cards, `.model D` and one
  analysis card (returned as `suggested_analysis`). F/H simulate in
  netlists but cannot be imported into a schematic yet.
* `document.save` / `document.open` use SPICE for `.cir .sp .spi .spice .net .ckt`.
