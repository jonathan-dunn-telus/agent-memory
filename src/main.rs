use clap::Parser;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = agent_memory::Cli::parse();
    match agent_memory::run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
