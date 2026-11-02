mod batch;
mod cli;

use batch::driver;
use clap::Parser;
use cli::{Cli, Command};

fn main() {
    match Cli::parse().command {
        Command::Build(flags) => {
            driver::build(&flags.path, &flags.emit);
        }
        Command::Run(flags) => {
            driver::run(&flags.path, &flags.emit);
        }
        Command::Check(flags) => {
            driver::check(&flags.path, &flags.emit);
        }
    }
}
