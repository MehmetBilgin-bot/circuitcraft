# CircuitCraft: command conventions

* Every action is an engine command named `area.verb` (`schematic.connect`,
  `sim.run_tran`, `verify.erc`). The UI, CLI and MCP all call the same ones.
* Inputs are validated against the command's JSON schema; unknown parameters
  are rejected. Read the schema with `find_commands {"id": ...}`.
* Errors carry a stable `code` (`invalid_params`, `document`, `simulation`,
  `unsupported`, `io`, `batch`) and a human-readable `message`.
* Mutating commands are recorded in undo history; a failing command never
  leaves a half-applied change.
* File commands (`document.save`, `document.open`) only work inside directories
  passed to the server with `--allow-path`. `document.export` /
  `document.import` move the same JSON as text and need no file access;
  `document.share_link` / `document.open_link` wrap it in a browser link
  (`#doc=<base64url>`, or `#example=<name>`).
