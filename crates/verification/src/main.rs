mod architecture;
mod checks;
mod configuration;
mod document;
mod errors;
mod main_helpers;
mod mcp;
mod messages;
mod outputs;
mod prompts;
mod rust_graph;
mod sample;
mod workspace;

use std::process::ExitCode;

fn main() -> ExitCode {
    match checks::run_ready() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
