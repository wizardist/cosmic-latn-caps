mod config;
mod daemon;
mod install;
mod layouts;

use std::process::ExitCode;

const USAGE: &str = "\
Caps Lock switches between the last-used Latin and non-Latin keyboard layouts in COSMIC.

Usage: cosmic-latn-caps <COMMAND>

Commands:
  run        Run the background helper (the service starts it)
  toggle     Switch to the last-used layout of the other script
  install    Install everything into the user session
  uninstall  Remove everything that install added
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["run"] => daemon::run(),
        ["toggle"] => daemon::request_toggle(),
        ["install"] => install::Paths::from_env().and_then(|p| install::install(&p)),
        ["uninstall"] => install::Paths::from_env().and_then(|p| install::uninstall(&p)),
        ["-h" | "--help"] => {
            print!("{USAGE}");
            Ok(())
        }
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
