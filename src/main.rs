mod batch;
mod cli;

use batch::driver;
use clap::Parser;
use cli::{Cli, Command};

fn main() {
    match Cli::parse().command {
        Command::Build(flags) => {
            driver::build(&flags.into_options());
        }
        Command::Run(flags) => {
            driver::run(&flags.into_options());
        }
        Command::Check(flags) => {
            driver::check(&flags.into_options());
        }
    }
}
