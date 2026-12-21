# CircuitCraft

Independent, open-source (MIT OR Apache-2.0), pure-Rust schematic capture,
mixed-signal / MCU circuit simulation and PCB design — desktop and browser,
with a built-in MCP server so AI agents can design and verify circuits using
the same commands as the UI.

> Status: round-3 vertical slice. See `plan/STATUS.md`.
>
> Türkçe: arayüz Türkçe desteklidir; öğrenci rehberi için
> [docs/tr/BASLANGIC.md](docs/tr/BASLANGIC.md).

```sh
cargo run -p circuitcraft                       # desktop app
cargo run -p circuitcraft-cli -- commands        # list engine commands
cargo run -p circuitcraft-cli -- simulate --example rc-lowpass --max-points 6
cargo run -p circuitcraft-cli -- snapshot --example rc-lowpass --view scope --out scope.png
cargo run -p circuitcraft-cli -- mcp --headless --allow-path ./designs
CIRCUITCRAFT_LANG=tr cargo run -p circuitcraft   # Turkish UI
cargo run -p circuitcraft-cli -- run examples/scripts/half_wave_rectifier.json
cargo xtask ci                                   # all gates
```

Contributors and agents: start with [AGENTS.md](AGENTS.md).
