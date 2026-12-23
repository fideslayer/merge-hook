//! `merge-hook`: `hook` (default), `install`, `login`, `uninstall`.

use std::io::{self, Write};
use std::process::ExitCode;

use anyhow::Result;
use merge_hook::account::login;
use merge_hook::config::Config;
use merge_hook::hook::{self, Guard, github::Cli};
use merge_hook::install;

const USAGE: &str = "usage: merge-hook [hook|install|login|uninstall]\n";

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_else(|| "hook".to_owned());
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("merge-hook: {err:#}");
            return ExitCode::from(1);
        }
    };
    let result = match command.as_str() {
        "hook" => {
            let guard = Guard {
                config: &config,
                gh: &Cli::default(),
            };
            return hook::run(io::stdin().lock(), io::stdout().lock(), &guard);
        }
        "install" => install_command(&config),
        "login" => sign_in(&config),
        "uninstall" => uninstall_command(&config),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("merge-hook: {err:#}");
            ExitCode::from(1)
        }
    }
}

fn install_command(config: &Config) -> Result<()> {
    let exe = std::env::current_exe()?;
    let settings = install::install(config, &exe)?;
    println!("Installed the hook in {}.", settings.display());
    sign_in(config)
}

fn uninstall_command(config: &Config) -> Result<()> {
    match install::uninstall(config)? {
        Some(path) => println!("Removed the hook from {}.", path.display()),
        None => println!("No Claude Code settings found. Nothing to remove."),
    }
    Ok(())
}

fn sign_in(config: &Config) -> Result<()> {
    login::login(config, &mut |url| {
        println!("Sign in at this address if the browser does not open:\n{url}");
        let _ = webbrowser::open(url);
        let _ = io::stdout().flush();
    })?;
    println!(
        "Signed in. Tokens are stored in {}.",
        config.auth_path().display()
    );
    Ok(())
}
