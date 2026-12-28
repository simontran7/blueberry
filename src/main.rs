use blueberry::batch::driver;
use blueberry::cli::{Cli, Command};
use clap::Parser;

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
