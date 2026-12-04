use clap::Parser;

fn main() -> std::process::ExitCode {
    tracing_subscriber::fmt()
        .without_time()
        .with_writer(std::io::stderr)
        .init();
    match wayloupe::run(wayloupe::Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
