use crate::{EngineError, Result, Session, schema};
use cc_doc::Schematic;
use serde_json::{Value, json};

pub type Handler = fn(&mut Session, &Value) -> Result<Value>;

/// A named command with explicit I/O schemas.
#[derive(Clone)]
pub struct CommandSpec {
    pub id: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
    /// Whether the command changes the document (recorded in undo history).
    pub mutates: bool,
    pub input_schema: Value,
    pub output_schema: Value,
    pub handler: Handler,
}

impl CommandSpec {
    pub fn describe(&self) -> Value {
        json!({
            "id": self.id,
            "category": self.category,
            "summary": self.summary,
            "mutates": self.mutates,
            "input_schema": self.input_schema,
            "output_schema": self.output_schema,
        })
    }
}

impl std::fmt::Debug for CommandSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommandSpec")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Maximum number of steps accepted by [`Registry::batch`].
pub const MAX_BATCH: usize = 10_000;

/// Commands that take a `sheet` parameter: they see that sheet as the
/// document's schematic (see [`on_sheet`]).
const ON_SHEET: [&str; 26] = [
    "capture.render",
    "design.inspect",
    "mcu.flash",
    "mcu.read_program",
    "schematic.add_bus",
    "schematic.add_component",
    "schematic.clear_own_values",
    "schematic.connect",
    "schematic.connect_bus",
    "schematic.copy",
    "schematic.disconnect",
    "schematic.label_wire",
    "schematic.list_buses",
    "schematic.list_own_values",
    "schematic.make_sheet",
    "schematic.move_component",
    "schematic.move_components",
    "schematic.paste",
    "schematic.remove_component",
    "schematic.remove_components",
    "schematic.rotate_component",
    "schematic.rotate_components",
    "schematic.set_footprint",
    "schematic.set_value",
    "schematic.set_wire_corners",
    "schematic.shape_bus",
];

/// Whether command `id` takes a `sheet` parameter.
pub fn works_on_sheet(id: &str) -> bool {
    ON_SHEET.contains(&id) || id == "schematic.toggle"
}

/// The command that tells a sheet's values, and may tell those its parts
/// have behind one block (the `place` parameter).
const AT_PLACE: &str = "design.inspect";

/// Runs `handler` with sheet `name` in the place of the document's
/// schematic, and puts the edited sheet back if it `mutates`.
fn on_sheet(
    handler: Handler,
    mutates: bool,
    name: &str,
    session: &mut Session,
    params: &Value,
) -> Result<Value> {
    let open = session.doc.schematic.open_sheet(name)?;
    instead(handler, session, params, open, |session, edited| {
        if mutates {
            session.doc.schematic.close_sheet(name, edited)?;
        }
        Ok(())
    })
}

/// Runs `handler` with `open` in the place of the document's schematic;
/// `close` gets it back afterwards.
fn instead(
    handler: Handler,
    session: &mut Session,
    params: &Value,
    open: Schematic,
    close: impl FnOnce(&mut Session, Schematic) -> Result<()>,
) -> Result<Value> {
    let top = std::mem::replace(&mut session.doc.schematic, open);
    let out = handler(session, params);
    let edited = std::mem::replace(&mut session.doc.schematic, top);
    let out = out?;
    close(session, edited)?;
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct Registry {
    commands: Vec<CommandSpec>,
}

impl Registry {
    /// Registry with every built-in command, sorted by id.
    pub fn builtin() -> Self {
        let mut commands = crate::commands::all();
        for c in &mut commands {
            if works_on_sheet(c.id)
                && let Some(Value::Object(props)) = c.input_schema.get_mut("properties")
            {
                props.insert(
                    "sheet".into(),
                    json!({
                        "type": ["string", "null"], "maxLength": 64,
                        "description": "Work on this sheet (schematic.list_sheets) instead of the top sheet; references and positions are those on the sheet, and an edit shows in every block of it."
                    }),
                );
                if c.id == AT_PLACE {
                    props.insert(
                        "place".into(),
                        json!({
                            "type": ["string", "null"], "maxLength": cc_doc::schematic::MAX_PATH_LEN,
                            "description": "Instead of `sheet`: the sheet that the block at this path (SH1, SH1.SH2) opens, with the values its parts have in that place."
                        }),
                    );
                }
            }
        }
        commands.sort_by_key(|c| c.id);
        Self { commands }
    }

    pub fn list(&self) -> &[CommandSpec] {
        &self.commands
    }

    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.iter().find(|c| c.id == id)
    }

    /// Case-insensitive search over ids, categories and summaries. All terms
    /// must match. An empty query returns everything.
    pub fn find(&self, query: &str) -> Vec<&CommandSpec> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        self.commands
            .iter()
            .filter(|c| {
                let hay = format!("{} {} {}", c.id, c.category, c.summary).to_ascii_lowercase();
                terms.iter().all(|t| hay.contains(t))
            })
            .collect()
    }

    /// Validates `params`, runs the command and records undo history.
    /// A failing mutating command leaves the document unchanged.
    pub fn call(&self, session: &mut Session, id: &str, params: &Value) -> Result<Value> {
        let spec = self
            .get(id)
            .ok_or_else(|| EngineError::UnknownCommand(id.to_owned()))?;
        let params = if params.is_null() {
            &Value::Object(Default::default())
        } else {
            params
        };
        schema::validate(&spec.input_schema, params).map_err(EngineError::InvalidParams)?;
        let sheet = params
            .get("sheet")
            .and_then(Value::as_str)
            .filter(|n| works_on_sheet(id) && !n.trim().is_empty());
        let place = params
            .get("place")
            .and_then(Value::as_str)
            .filter(|n| id == AT_PLACE && !n.trim().is_empty());
        if place.is_some() && sheet.is_some() {
            return Err(EngineError::InvalidParams(
                "give either sheet or place".into(),
            ));
        }
        let run = |session: &mut Session| match (place, sheet) {
            (Some(path), _) => {
                let open = session.doc.schematic.open_place(path.trim())?;
                instead(spec.handler, session, params, open, |_, _| Ok(()))
            }
            (None, Some(name)) => on_sheet(spec.handler, spec.mutates, name, session, params),
            (None, None) => (spec.handler)(session, params),
        };
        if !spec.mutates {
            return run(session);
        }
        let before = session.doc.clone();
        let done = run(session).and_then(|v| {
            // A sheet never holds itself, and all sheets together stay
            // within the document's limits.
            session.doc.schematic.check_hierarchy()?;
            Ok(v)
        });
        match done {
            Ok(v) => {
                // Pours are filled again around whatever changed.
                if !session.doc.board.pours.is_empty() && before.board != session.doc.board {
                    cc_pcb_geom::pour::fill_pours(&mut session.doc.board);
                }
                // Board-only changes leave simulation results valid.
                let circuit_changed = before.schematic != session.doc.schematic
                    || before.parameters != session.doc.parameters;
                session.history.record(id, before);
                session.revision += 1;
                if circuit_changed {
                    session.clear_results();
                }
                Ok(v)
            }
            Err(e) => {
                session.doc = before;
                Err(e)
            }
        }
    }

    /// Runs `steps` (`[{"command": id, "params": {...}}, ...]`) atomically: if
    /// any step fails the document is restored and the failing index reported.
    pub fn batch(&self, session: &mut Session, steps: &Value) -> Result<Value> {
        let steps = steps
            .as_array()
            .ok_or_else(|| EngineError::InvalidParams("batch expects an array of steps".into()))?;
        if steps.len() > MAX_BATCH {
            return Err(EngineError::InvalidParams(format!(
                "batch longer than {MAX_BATCH} steps"
            )));
        }
        let snapshot = session.clone();
        let mut results = Vec::with_capacity(steps.len());
        for (index, step) in steps.iter().enumerate() {
            let command = step
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let params = step.get("params").cloned().unwrap_or(Value::Null);
            match self.call(session, &command, &params) {
                Ok(v) => results.push(v),
                Err(e) => {
                    *session = snapshot;
                    return Err(EngineError::Batch {
                        index,
                        command,
                        source: Box::new(e),
                    });
                }
            }
        }
        Ok(json!({ "results": results }))
    }
}
