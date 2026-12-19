mod daemon;
mod install;
mod layouts;
mod ron_edit;
mod xkb;

use std::process::ExitCode;

const USAGE: &str = "\
Caps Lock switches between the last-used Latin and non-Latin keyboard layouts in COSMIC.

Usage: cosmic-latn-caps <COMMAND>

Commands:
  run                    Run the background helper (the service starts it)
  toggle                 Switch to the last-used layout of the other script
  status                 Show the layouts, the active one and the last-used ones
  check                  Test the keymap with the XKB option; changes nothing
  install [--dry-run]    Install everything into the user session
  uninstall [--dry-run]  Remove everything that install added

Options:
  -h, --help     Show this help
  -V, --version  Show the version
";

enum Cmd {
    Help,
    Version,
    Run,
    Toggle,
    Status,
    Check,
    Install { dry_run: bool },
    Uninstall { dry_run: bool },
}

fn parse(args: &[String]) -> Result<Cmd, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let dry_run = |rest: &[&str]| match rest {
        [] => Ok(false),
        ["--dry-run"] => Ok(true),
        _ => Err(format!("unexpected arguments: {}", rest.join(" "))),
    };
    let no_args = |cmd: Cmd, rest: &[&str]| match rest {
        [] => Ok(cmd),
        _ => Err(format!("unexpected arguments: {}", rest.join(" "))),
    };
    match args.as_slice() {
        [] | ["-h" | "--help" | "help", ..] => Ok(Cmd::Help),
        ["-V" | "--version", ..] => Ok(Cmd::Version),
        ["run", rest @ ..] => no_args(Cmd::Run, rest),
        ["toggle", rest @ ..] => no_args(Cmd::Toggle, rest),
        ["status", rest @ ..] => no_args(Cmd::Status, rest),
        ["check", rest @ ..] => no_args(Cmd::Check, rest),
        ["install", rest @ ..] => dry_run(rest).map(|dry_run| Cmd::Install { dry_run }),
        ["uninstall", rest @ ..] => dry_run(rest).map(|dry_run| Cmd::Uninstall { dry_run }),
        [other, ..] => Err(format!("unknown command: {other}")),
    }
}

fn run(cmd: Cmd) -> anyhow::Result<()> {
    match cmd {
        Cmd::Help => print!("{USAGE}"),
        Cmd::Version => println!("cosmic-latn-caps {}", env!("CARGO_PKG_VERSION")),
        Cmd::Run => daemon::run()?,
        Cmd::Toggle => {
            daemon::request("toggle")?;
        }
        Cmd::Status => print!("{}", daemon::request("status")?),
        Cmd::Check => install::check(&install::Paths::from_env()?)?,
        Cmd::Install { dry_run } => install::install(&install::Paths::from_env()?, dry_run)?,
        Cmd::Uninstall { dry_run } => install::uninstall(&install::Paths::from_env()?, dry_run)?,
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match parse(&args) {
        Ok(cmd) => cmd,
        Err(err) => {
            eprint!("error: {err}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Cmd, String> {
        parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_commands() {
        assert!(matches!(p(&[]), Ok(Cmd::Help)));
        assert!(matches!(p(&["--version"]), Ok(Cmd::Version)));
        assert!(matches!(p(&["toggle"]), Ok(Cmd::Toggle)));
        assert!(matches!(
            p(&["install"]),
            Ok(Cmd::Install { dry_run: false })
        ));
        assert!(matches!(
            p(&["uninstall", "--dry-run"]),
            Ok(Cmd::Uninstall { dry_run: true })
        ));
        assert!(p(&["status", "--dry-run"]).is_err());
        assert!(p(&["install", "--force"]).is_err());
        assert!(p(&["frobnicate"]).is_err());
    }
}
