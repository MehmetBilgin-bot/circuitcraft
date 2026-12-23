use crate::{EngineError, Result, Session, schema};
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

#[derive(Debug, Clone)]
pub struct Registry {
    commands: Vec<CommandSpec>,
}

impl Registry {
    /// Registry with every built-in command, sorted by id.
    pub fn builtin() -> Self {
        let mut commands = crate::commands::all();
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
        if !spec.mutates {
            return (spec.handler)(session, params);
        }
        let before = session.doc.clone();
        match (spec.handler)(session, params) {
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
