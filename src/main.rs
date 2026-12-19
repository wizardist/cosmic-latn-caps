mod daemon;
mod install;
mod layouts;
mod ron_edit;
mod xkb;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the background helper that tracks layouts and switches them
    Run,
    /// Switch to the last-used layout of the other script (bound to Caps Lock)
    Toggle,
    /// Show the layouts, their scripts and the switch history
    Status,
    /// Check that the XKB option works with the configured layouts; changes nothing
    Check,
    /// Install the binary, XKB option, service and Caps Lock shortcut
    Install {
        /// Show what would change, but change nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove everything that install added
    Uninstall {
        /// Show what would change, but change nothing
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    match Cli::parse().command {
        Cmd::Run => daemon::run(),
        Cmd::Toggle => daemon::request("toggle").map(|_| ()),
        Cmd::Status => daemon::request("status").map(|s| print!("{s}")),
        Cmd::Check => install::check(&install::Paths::from_env()?),
        Cmd::Install { dry_run } => install::install(&install::Paths::from_env()?, dry_run),
        Cmd::Uninstall { dry_run } => install::uninstall(&install::Paths::from_env()?, dry_run),
    }
}
