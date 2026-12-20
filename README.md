# CircuitCraft

Independent, open-source (MIT OR Apache-2.0), pure-Rust schematic capture,
mixed-signal / MCU circuit simulation and PCB design — desktop and browser,
with a built-in MCP server so AI agents can design and verify circuits using
the same commands as the UI.

> Status: round-1 vertical slice. See `plan/STATUS.md`.

```sh
cargo run -p circuitcraft                       # desktop app
cargo run -p circuitcraft-cli -- commands        # list engine commands
cargo run -p circuitcraft-cli -- simulate --example rc-lowpass --max-points 6
cargo run -p circuitcraft-cli -- snapshot --example rc-lowpass --view scope --out scope.png
cargo run -p circuitcraft-cli -- mcp --headless --allow-path ./designs
cargo xtask ci                                   # all gates
```

Contributors and agents: start with [AGENTS.md](AGENTS.md).
