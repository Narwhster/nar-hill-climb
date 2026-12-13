use crate::document::{Report, heading};
use nar_hill_climb::adapters::config::{
    FileConfig, Installation, PartialClimbConfig, ResolvedDefaults,
};
use nar_hill_climb::entrypoints::mcp::StartClimbParams;
use schemars::schema_for;
use serde_json::{Map, Value, json};
use std::fmt::Write as _;

pub fn render() -> Report<String> {
    let schema = serde_json::to_value(schema_for!(FileConfig))?;
    let launch = serde_json::to_value(schema_for!(StartClimbParams))?;
    let values = json!({
        "defaults": ResolvedDefaults::from_partial(PartialClimbConfig::default())?,
        "installation": Installation::default(),
    });
    let mut out = heading("Configuration");
    out.push_str("Only the global file can set `[installation]`. Both files accept `[defaults]`. ★ marks settings you can also supply directly to `start_climb`. A climb needs principles and models, which can come from any of those sources.\n");
    let defs = schema
        .get("$defs")
        .and_then(Value::as_object)
        .ok_or("missing config definitions")?;
    let sections = properties(&schema)?;
    for (section, field) in sections {
        let key = reference(field).ok_or("expected a config section")?;
        let def = defs.get(key).ok_or("unknown config section")?;
        let overrides = if section == "defaults" {
            &launch
        } else {
            &Value::Null
        };
        table(&mut out, section, def, defs, values.get(section), overrides)?;
        for (name, nested) in properties(def)? {
            let path = format!("{section}.{name}");
            if let Some(child) = defs.get(&path)
                && reference(nested) == Some(&path)
            {
                table(&mut out, &path, child, defs, None, &Value::Null)?;
            }
        }
    }
    for (name, def) in defs {
        if sections
            .values()
            .any(|field| reference(field) == Some(name))
            || name.contains('.')
        {
            continue;
        }
        if def.get("properties").is_some() {
            table(&mut out, name, def, defs, None, &Value::Null)?;
        } else if let Some(options) = def.get("oneOf").and_then(Value::as_array) {
            writeln!(out, "\n## {name}\n")?;
            for option in options {
                let fields = properties(option)?;
                for (key, field) in fields {
                    if let Some(value) = field.get("const") {
                        writeln!(out, "- `{key} = {value}`")?;
                    } else {
                        writeln!(out, "  - `{key}` · {}", field_type(field, defs)?)?;
                    }
                }
            }
        }
    }
    examples(&mut out)?;
    Ok(out)
}

fn examples(out: &mut String) -> Report<()> {
    let global: FileConfig = toml::from_str(include_str!("../../../examples/config.toml"))?;
    let project = r#"[defaults]
principles = ["principles/cli.md"]
max_concurrency = 2
max_rounds = 4"#;
    let request = json!({
        "repo_path": "/work/cli",
        "rotation": [
            {"climbers": ["neon", "astra"], "comparers": ["opus"]},
            {"climbers": ["opus"], "comparers": ["astra", "astra", "neon"]}
        ],
        "min_pass_ratio": 0
    });
    out.push_str("\n## How a climb takes shape\n\nEach row shows the workers for that round if the climb continues. Repeated names mean separate workers. The concurrency limit determines how many run at once.\n");
    out.push_str("\n### Global defaults\n\nUsing [the example config](../examples/config.toml) as the global file.\n");
    plan(out, global.defaults.clone())?;
    let repo: FileConfig = toml::from_str(project)?;
    let defaults = global.defaults.with_overrides(repo.defaults);
    writeln!(
        out,
        "\n### In one project\n\nAdding `.nar-hill-climb.toml` at the repository root.\n\n```toml\n{project}\n```"
    )?;
    plan(out, defaults.clone())?;
    writeln!(
        out,
        "\n### For one climb in that project\n\nPassing these arguments to `start_climb`.\n\n```json\n{}\n```",
        serde_json::to_string_pretty(&request)?
    )?;
    let call: StartClimbParams = serde_json::from_value(request)?;
    plan(out, defaults.with_overrides(call.overrides))
}

fn plan(out: &mut String, preferences: PartialClimbConfig) -> Report<()> {
    let settings = ResolvedDefaults::from_partial(preferences)?;
    let rotation = settings.selection.ok_or("missing example models")?.rotation;
    let principles = settings
        .principles
        .ok_or("missing example principles")?
        .join(", ");
    writeln!(
        out,
        "\n`{principles}` · minimum pass rate {} · concurrency {} · round limit {}\n",
        settings.min_pass_ratio.percentage(),
        settings.max_concurrency,
        settings.max_rounds
    )?;
    out.push_str("| Round | Climbers | Comparers per change |\n| --- | --- | --- |\n");
    for index in 1..=settings.max_rounds {
        let round = rotation.at(index);
        let (climbers, comparers) = round.names();
        writeln!(out, "| {index} | {climbers} | {comparers} |")?;
    }
    Ok(())
}

fn properties(schema: &Value) -> Report<&Map<String, Value>> {
    schema
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(|| "expected object fields".into())
}

fn non_null(field: &Value) -> impl Iterator<Item = &Value> {
    field
        .get("anyOf")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|v| v.get("type").and_then(Value::as_str) != Some("null"))
}

fn reference(field: &Value) -> Option<&str> {
    field
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/$defs/"))
        .or_else(|| non_null(field).find_map(reference))
}

fn field_type(field: &Value, defs: &Map<String, Value>) -> Report<String> {
    if let Some(key) = reference(field) {
        let nested = defs
            .get(key)
            .ok_or_else(|| format!("unknown config type {key}"))?;
        if let Some(values) = nested.get("enum").and_then(Value::as_array) {
            return Ok(values
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "));
        }
        if nested.get("anyOf").is_some() {
            return Ok(non_null(nested)
                .map(|v| field_type(v, defs))
                .collect::<Report<Vec<_>>>()?
                .join(" or "));
        }
        return Ok(key.to_owned());
    }
    if let Some(items) = field.get("items") {
        return Ok(format!("{}[]", field_type(items, defs)?));
    }
    if let Some(value) = field.get("additionalProperties") {
        return Ok(format!("Map of {}", field_type(value, defs)?));
    }
    let ty = field
        .get("type")
        .ok_or_else(|| format!("unknown config field {field}"))?;
    let ty = ty.as_str().or_else(|| {
        ty.as_array()?
            .iter()
            .filter_map(Value::as_str)
            .find(|&v| v != "null")
    });
    Ok(match ty {
        Some("string") => "String".into(),
        Some("boolean") => "Boolean".into(),
        Some("integer") => field
            .get("minimum")
            .map_or_else(|| "Integer".to_owned(), |min| format!("Integer ≥ {min}")),
        Some("number") => {
            let Some(max) = field.get("maximum").and_then(Value::as_f64) else {
                return Ok("Number".into());
            };
            if let Some(min) = field.get("exclusiveMinimum") {
                format!("({min}, {max}]")
            } else if let Some(min) = field.get("minimum").and_then(Value::as_f64) {
                format!("{min}–{max}")
            } else {
                format!("Number ≤ {max}")
            }
        }
        _ => return Err(format!("unsupported config type {field}").into()),
    })
}

fn display_default(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    if let Some(list) = value.as_array() {
        return list
            .iter()
            .map(|item| display_default(item.get("name").unwrap_or(item)))
            .collect::<Vec<_>>()
            .join(", ");
    }
    value.to_string()
}

fn table(
    out: &mut String,
    name: &str,
    schema: &Value,
    defs: &Map<String, Value>,
    defaults: Option<&Value>,
    overrides: &Value,
) -> Report<()> {
    writeln!(out, "\n## {name}\n")?;
    out.push_str("| Setting | Type | Default | Meaning |\n| --- | --- | --- | --- |\n");
    for (key, field) in properties(schema)? {
        let ty = field_type(field, defs)?;
        if ty == format!("{name}.{key}") {
            continue;
        }
        let star = if overrides
            .get("properties")
            .and_then(|p| p.get(key))
            .is_some()
        {
            "★ "
        } else {
            ""
        };
        let required = schema
            .get("required")
            .and_then(Value::as_array)
            .is_some_and(|r| r.iter().any(|v| v == key));
        let fallback = defaults
            .and_then(|v| v.get(key))
            .filter(|v| !v.is_null())
            .map(display_default)
            .or_else(|| {
                field
                    .get("default")
                    .filter(|v| !v.is_null())
                    .map(display_default)
            })
            .unwrap_or_else(|| {
                if required
                    || (name == "defaults" && matches!(key.as_str(), "models" | "principles"))
                {
                    "Required".into()
                } else {
                    "—".into()
                }
            });
        let description = field
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default();
        writeln!(out, "| {star}`{key}` | {ty} | {fallback} | {description} |")?;
    }
    Ok(())
}
