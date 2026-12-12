use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::Path;
use wordcel_web::{inventory::Library, Result};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Request {
    Inventory,
    Preferences {
        preferences: Value,
    },
    Lookup {
        text: String,
        language: String,
        target: Option<String>,
        limit: Option<usize>,
        tolerant: bool,
    },
}

pub fn serve(path: &Path) -> Result<()> {
    let mut library = Library::open(path, None)?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let response = match serde_json::from_str(&line?)? {
            Request::Inventory => json!({"packs": library.packs, "errors": library.errors}),
            Request::Preferences { preferences } => {
                library = Library::open(path, Some(&preferences))?;
                Value::Null
            }
            Request::Lookup {
                text,
                language,
                target,
                limit,
                tolerant,
            } => serde_json::to_value(library.lookup(
                &text,
                &language,
                target.as_deref(),
                limit,
                tolerant,
            )?)?,
        };
        serde_json::to_writer(&mut output, &response)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
