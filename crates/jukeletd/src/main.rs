//! The Jukelet daemon.
//!
//! For now it has one thing to run: `jukeletd demo`, a node with simulated devices and generated sound, for
//! trying Jukelet and for working on it without any hardware (NF-DEV-1). Running a household's own
//! configuration comes with milestone 0.1.

mod demo;
mod plugins;
mod sound;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: jukeletd demo [--port <port>] [--dir <folder>]
       jukeletd --version

  demo           Start a node with simulated devices and generated sound.
  --port <port>  The port of the API on this machine (default 7878; 0 picks a free one).
  --dir <folder> Where the demo keeps its sound files (default: a folder in the system's temporary directory).
";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Command {
    Demo { port: u16, folder: Option<PathBuf> },
    Version,
    Help,
}

fn parse(arguments: &[String]) -> Result<Command, String> {
    let mut arguments = arguments.iter().map(String::as_str);
    match arguments.next() {
        None | Some("--help" | "-h" | "help") => Ok(Command::Help),
        Some("--version" | "-V") => Ok(Command::Version),
        Some("demo") => {
            let (mut port, mut folder) = (7878, None);
            while let Some(option) = arguments.next() {
                let mut value = || arguments.next().ok_or(format!("{option} needs a value"));
                match option {
                    "--port" => {
                        let text = value()?;
                        port = text
                            .parse()
                            .map_err(|_| format!("'{text}' is not a port"))?;
                    }
                    "--dir" => folder = Some(PathBuf::from(value()?)),
                    other => return Err(format!("demo has no option '{other}'")),
                }
            }
            Ok(Command::Demo { port, folder })
        }
        Some(other) => Err(format!("there is no command '{other}'")),
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match parse(&arguments) {
        Ok(Command::Help) => print!("{USAGE}"),
        Ok(Command::Version) => println!("jukeletd {}", env!("CARGO_PKG_VERSION")),
        Ok(Command::Demo { port, folder }) => {
            if let Err(problems) = demo::run(port, folder) {
                for problem in problems {
                    eprintln!("jukeletd: {problem}");
                }
                return ExitCode::FAILURE;
            }
        }
        Err(problem) => {
            eprintln!("jukeletd: {problem}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(line: &str) -> Result<Command, String> {
        parse(
            &line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn the_command_line() {
        assert_eq!(command(""), Ok(Command::Help));
        assert_eq!(command("--help"), Ok(Command::Help));
        assert_eq!(command("--version"), Ok(Command::Version));
        assert_eq!(
            command("demo"),
            Ok(Command::Demo {
                port: 7878,
                folder: None
            })
        );
        assert_eq!(
            command("demo --dir /tmp/jukelet --port 0"),
            Ok(Command::Demo {
                port: 0,
                folder: Some("/tmp/jukelet".into())
            })
        );
        assert_eq!(command("demo --port"), Err("--port needs a value".into()));
        assert_eq!(
            command("demo --port seventy"),
            Err("'seventy' is not a port".into())
        );
        assert_eq!(
            command("demo --port 70000"),
            Err("'70000' is not a port".into())
        );
        assert_eq!(
            command("demo --loud"),
            Err("demo has no option '--loud'".into())
        );
        assert_eq!(command("serve"), Err("there is no command 'serve'".into()));
    }
}
