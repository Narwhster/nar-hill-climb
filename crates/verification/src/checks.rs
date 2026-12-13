use std::path::Path;
use std::process::Command;

use crate::architecture::{ARCHITECTURE_REL_PATH, generate_and_check};
use crate::workspace::discover_workspace;
use crate::{configuration, errors, mcp, messages, outputs, prompts, sample};

pub fn run_ready() -> Result<(), String> {
    let workspace = discover_workspace()?;

    println!("[1/7] cargo fmt --all -- --check");
    run_cargo(&workspace.root, &["fmt", "--all", "--", "--check"])?;

    println!("[2/7] cargo clippy --workspace --all-targets -- -D warnings");
    run_cargo(
        &workspace.root,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;

    println!("[3/7] architecture graph ({ARCHITECTURE_REL_PATH})");
    let arch = generate_and_check(&workspace)?;
    if arch.changed {
        println!(
            "note: `{ARCHITECTURE_REL_PATH}` changed. Review the updated diagram for unintended dependency directions or misplaced modules."
        );
    }
    if !arch.cycle_messages.is_empty() {
        for msg in &arch.cycle_messages {
            eprintln!("error: {msg}");
        }
        return Err(format!(
            "dependency cycle(s) detected; inspect red arrows in `{}`",
            arch.path.display()
        ));
    }

    println!("[4/7] cargo test --workspace");
    run_cargo(&workspace.root, &["test", "--workspace"])?;

    println!("[5/7] CLI smoke check");
    for krate in &workspace.crates {
        if krate.has_default_bin {
            run_cargo_quiet_stdout(
                &workspace.root,
                &["run", "--quiet", "--bin", &krate.name, "--", "--help"],
            )?;
        }
    }

    println!("[6/7] MCP contract");
    let (mcp_doc, registered_tools) = mcp::render().map_err(|e| e.to_string())?;
    println!("[7/7] application contracts");
    let samples = sample::collect().map_err(|e| e.to_string())?;
    let docs = [
        ("MCP", mcp_doc),
        (
            "CONFIGURATION",
            configuration::render().map_err(|e| e.to_string())?,
        ),
        ("PROMPTS", prompts::render().map_err(|e| e.to_string())?),
        (
            "MESSAGES",
            messages::render(&samples.messages).map_err(|e| e.to_string())?,
        ),
        (
            "TOOL_OUTPUTS",
            outputs::render(&registered_tools, &samples).map_err(|e| e.to_string())?,
        ),
        (
            "ERRORS",
            errors::render(&registered_tools).map_err(|e| e.to_string())?,
        ),
    ];
    for (name, body) in docs {
        let path = workspace
            .root
            .join("verification")
            .join(format!("{name}.md"));
        if std::fs::read_to_string(&path).ok().as_ref() != Some(&body) {
            std::fs::write(&path, body).map_err(|err| format!("{}: {err}", path.display()))?;
            println!("updated verification/{name}.md");
        }
    }

    println!("ready: all checks passed");
    Ok(())
}

fn run_cargo(cwd: &Path, args: &[&str]) -> Result<(), String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(cwd)
        .args(args)
        .status()
        .map_err(|err| format!("failed to run `cargo {}`: {err}", args.join(" ")))?;

    if !status.success() {
        return Err(format!("`cargo {}` failed ({status})", args.join(" ")));
    }
    Ok(())
}

fn run_cargo_quiet_stdout(cwd: &Path, args: &[&str]) -> Result<(), String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(cwd)
        .args(args)
        .output()
        .map_err(|err| format!("failed to run `cargo {}`: {err}", args.join(" ")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.is_empty() {
            eprint!("{stderr}");
        }
        return Err(format!(
            "`cargo {}` failed ({})",
            args.join(" "),
            output.status
        ));
    }
    Ok(())
}
