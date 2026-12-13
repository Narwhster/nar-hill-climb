use crate::document::{Report, blockquote, heading};
use nar_hill_climb::entrypoints::mcp::{HillClimbMcpServer, SERVER_INSTRUCTIONS};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fmt::Write as _;

pub fn render() -> Report<(String, BTreeSet<String>)> {
    let mut tools = HillClimbMcpServer::registered_tools();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    let tool_names: BTreeSet<String> = tools.iter().map(|t| t.name.to_string()).collect();

    let list = json!({"tools": tools});
    let bytes = SERVER_INSTRUCTIONS.len() + serde_json::to_vec(&list)?.len();
    let mut out = heading("MCP");
    write!(
        out,
        "Server instructions and tool definitions ({} bytes of text and compact JSON).\n\n",
        format_count(bytes)
    )?;
    push_line(&mut out, "## Server instructions\n");
    blockquote(&mut out, SERVER_INSTRUCTIONS);
    push_line(&mut out, "\n## Tools\n");
    for tool in &tools {
        push_line(&mut out, &format!("### `{}`\n", tool.name));
        if let Some(description) = &tool.description {
            blockquote(&mut out, description);
            out.push('\n');
        }
        let schema = serde_json::to_value(&tool.input_schema)?;
        if let Some(text) = schema.get("description").and_then(Value::as_str) {
            blockquote(&mut out, text);
            out.push('\n');
        }
        render_object_properties(&mut out, &schema, "Parameter", "No parameters.");
        if let Some(defs) = schema.get("$defs").and_then(Value::as_object) {
            for (name, def) in defs {
                render_def_section(&mut out, name, def);
            }
        }
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    Ok((out, tool_names))
}

fn render_def_section(out: &mut String, name: &str, schema: &Value) {
    push_line(out, &format!("#### `{name}`"));
    out.push('\n');
    if let Some(desc) = schema.get("description").and_then(Value::as_str)
        && !desc.is_empty()
    {
        blockquote(out, desc);
        out.push('\n');
    }

    if let Some(variants) = schema
        .get("oneOf")
        .or_else(|| schema.get("anyOf"))
        .and_then(Value::as_array)
    {
        push_line(out, "| Option | Description |");
        push_line(out, "| --- | --- |");
        for variant in variants {
            let label = format_variant(variant);
            let desc = variant
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            push_line(
                out,
                &format!(
                    "| {} | {} |",
                    escape_table_cell(&label),
                    escape_table_cell(desc)
                ),
            );
        }
        out.push('\n');
        return;
    }

    if schema
        .get("properties")
        .and_then(Value::as_object)
        .is_some()
    {
        render_object_properties(out, schema, "Field", "No fields.");
        return;
    }

    push_line(out, &format!("Type: `{}`", format_schema_type(schema)));
    out.push('\n');
}

fn render_object_properties(
    out: &mut String,
    schema: &Value,
    name_heading: &str,
    empty_label: &str,
) {
    let Some(props) = schema.get("properties").and_then(Value::as_object) else {
        push_line(out, &format!("_{empty_label}_"));
        out.push('\n');
        return;
    };
    if props.is_empty() {
        push_line(out, &format!("_{empty_label}_"));
        out.push('\n');
        return;
    }

    let required_set: BTreeSet<&str> = required_field_list(schema).into_iter().collect();

    let mut ordered: Vec<(&String, &Value, bool)> = props
        .iter()
        .map(|(name, prop_schema)| (name, prop_schema, required_set.contains(name.as_str())))
        .collect();
    ordered.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(b.0)));

    push_line(
        out,
        &format!("| {name_heading} | Type | Required | Description |"),
    );
    push_line(out, "| --- | --- | --- | --- |");
    for (name, prop_schema, is_required) in ordered {
        let ty = format_schema_type(prop_schema);
        let req = if is_required { "yes" } else { "no" };
        let desc = prop_schema
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        push_line(
            out,
            &format!(
                "| `{name}` | `{}` | {req} | {} |",
                escape_table_cell(&ty),
                escape_table_cell(desc),
            ),
        );
    }
    out.push('\n');
}

fn required_field_list(schema: &Value) -> Vec<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map_or_default(|arr| arr.iter().filter_map(Value::as_str).collect())
}

fn format_variant(schema: &Value) -> String {
    if let Some(const_val) = schema.get("const") {
        return format!("`{const_val}`");
    }
    format!("`{}`", format_schema_type(schema))
}

fn format_schema_type(schema: &Value) -> String {
    let base = if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        ref_short_name(reference).to_owned()
    } else if let Some(const_val) = schema.get("const") {
        const_val.to_string()
    } else if let Some(enum_vals) = schema.get("enum").and_then(Value::as_array) {
        enum_vals
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join(" | ")
    } else if let Some(ty) = schema.get("type") {
        format_type_field(ty, schema)
    } else if let Some(variants) = schema
        .get("oneOf")
        .or_else(|| schema.get("anyOf"))
        .and_then(Value::as_array)
    {
        variants
            .iter()
            .map(format_schema_type)
            .collect::<Vec<_>>()
            .join(" | ")
    } else {
        "any".to_owned()
    };

    let mut qualifiers = Vec::new();
    if let Some(fmt) = schema.get("format").and_then(Value::as_str) {
        qualifiers.push(fmt.to_owned());
    }
    if let Some(min) = schema.get("minimum") {
        qualifiers.push(format!(">= {min}"));
    }
    if let Some(max) = schema.get("maximum") {
        qualifiers.push(format!("<= {max}"));
    }
    if let Some(default_val) = schema.get("default") {
        qualifiers.push(format!("default: {default_val}"));
    }

    if qualifiers.is_empty() {
        base
    } else {
        format!("{base} ({})", qualifiers.join(", "))
    }
}

fn format_type_field(ty: &Value, schema: &Value) -> String {
    match ty {
        Value::String(kind) => format_single_type(kind, schema),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .map(|kind| format_single_type(kind, schema))
            .collect::<Vec<_>>()
            .join(" | "),
        _ => "any".to_owned(),
    }
}

fn format_single_type(kind: &str, schema: &Value) -> String {
    match kind {
        "array" => {
            if let Some(items) = schema.get("items") {
                format!("array<{}>", format_schema_type(items))
            } else {
                "array".to_owned()
            }
        }
        "object" => {
            if let Some(addl) = schema.get("additionalProperties")
                && addl.is_object()
            {
                format!("object<string, {}>", format_schema_type(addl))
            } else {
                "object".to_owned()
            }
        }
        other => other.to_owned(),
    }
}

fn ref_short_name(reference: &str) -> &str {
    reference.rsplit('/').next().unwrap_or(reference)
}

fn push_line(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

fn escape_table_cell(text: &str) -> String {
    text.replace('\n', " ").replace('|', "\\|")
}

fn format_count(n: usize) -> String {
    let digits = n.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        let remaining = len.saturating_sub(idx);
        if idx > 0 && remaining % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
