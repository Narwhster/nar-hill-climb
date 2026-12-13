#[tokio::main]
async fn main() -> std::process::ExitCode {
    nar_hill_climb::entrypoints::cli::main().await
}
