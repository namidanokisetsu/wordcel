#[path = "placement.rs"]
mod placement;

fn invalid() -> String {
    String::from("ValueError: Invalid geometry")
}

fn coords<const N: usize>(values: Vec<i64>) -> Result<[i64; N], String> {
    values.try_into().map_err(|_| invalid())
}

#[allow(clippy::too_many_arguments)]
pub fn place(
    point: Vec<i64>,
    size: Vec<i64>,
    expanded: Vec<i64>,
    area: Vec<i64>,
    preference: String,
    vertical: bool,
    down: bool,
    source: Vec<i64>,
) -> Result<Vec<i64>, String> {
    let placement = placement::Placement {
        point: coords(point)?,
        area: coords(area)?,
        source: if source.is_empty() {
            None
        } else {
            Some(coords(source)?)
        },
        preference: &preference,
        vertical,
        expand_down: down,
    };
    let size = coords(size)?;
    let expanded = coords(expanded)?;
    let preview = placement.geometry(size, expanded).ok_or_else(invalid)?;
    let pinned = placement.resized(preview, expanded);
    let compact = placement.resized(pinned, size);
    Ok([preview, pinned, compact].concat())
}
