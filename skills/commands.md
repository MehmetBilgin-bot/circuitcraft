# CircuitCraft: command conventions

* Every action is an engine command named `area.verb` (`schematic.connect`,
  `sim.run_tran`, `verify.erc`). The UI, CLI and MCP all call the same ones.
* Inputs are validated against the command's JSON schema; unknown parameters
  are rejected. Read the schema with `find_commands {"id": ...}`.
* Errors carry a stable `code` (`invalid_params`, `document`, `simulation`,
  `unsupported`, `io`, `batch`) and a human-readable `message`.
* Mutating commands are recorded in undo history; a failing command never
  leaves a half-applied change.
* Hierarchical sheets: `schematic.add_sheet` (empty, with ports) or
  `schematic.make_sheet` (from existing parts) store a sheet;
  `schematic.add_component {"kind": "sheet", "value": "<sheet>"}` places a
  block that opens it, any number of times. Schematic commands draw on a sheet
  with `"sheet": "<name>"` and plain references (`R1`). Everything else
  (simulation signals, `sim.step`, BOM, board, `mcu.flash`,
  `schematic.toggle`) calls a part by its path, `SH1.R1`, and a net local to a
  sheet likewise, `v(sh1.mid)`. A `sheet_port` is a pin of the block (rotation
  180 = right side); ground and power ports are the same net on every sheet.
  `schematic.list_sheets` shows sheets, pins and places. An edit on a sheet
  changes every place of it.
* File commands (`document.save`, `document.open`) only work inside directories
  passed to the server with `--allow-path`. `document.export` /
  `document.import` move the same JSON as text and need no file access;
  `document.share_link` / `document.open_link` wrap it in a browser link
  (`#doc=<base64url>`, or `#example=<name>`).
