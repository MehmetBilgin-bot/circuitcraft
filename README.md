# CircuitCraft

Independent, open-source (MIT OR Apache-2.0), pure-Rust schematic capture,
mixed-signal / MCU circuit simulation and PCB design — desktop and browser,
with a built-in MCP server so AI agents can design and verify circuits using
the same commands as the UI.

> Status: round-10 vertical slice. See `plan/STATUS.md`.
>
> Türkçe: arayüz Türkçe desteklidir; öğrenci rehberi için
> [docs/tr/BASLANGIC.md](docs/tr/BASLANGIC.md).

**Try it without installing:** <https://mehmetbilgin-bot.github.io/circuitcraft/>
(browser build, published from `main`). Ready-to-run desktop packages for
Windows, macOS and Linux are attached to
[releases](https://github.com/MehmetBilgin-bot/circuitcraft/releases).

```sh
cargo run -p circuitcraft                       # desktop app
cargo run -p circuitcraft-cli -- commands        # list engine commands
cargo run -p circuitcraft-cli -- simulate --example rc-lowpass --max-points 6
cargo run -p circuitcraft-cli -- snapshot --example rc-lowpass --view scope --out scope.png
cargo run -p circuitcraft-cli -- mcp --headless --allow-path ./designs
CIRCUITCRAFT_LANG=tr cargo run -p circuitcraft   # Turkish UI
cargo run -p circuitcraft-cli -- run examples/scripts/half_wave_rectifier.json
cargo xtask ci                                   # all gates
(cd apps/circuitcraft-web && trunk build --release --public-url ./)  # browser bundle → dist/
```

Interoperates with other SPICE tools: designs save/open as classic SPICE
netlists (`.cir`, `.sp`, `.net`, …), validated against ngspice. Professional
priorities: [plan/ROADMAP.md](plan/ROADMAP.md).

Contributors and agents: start with [AGENTS.md](AGENTS.md).
