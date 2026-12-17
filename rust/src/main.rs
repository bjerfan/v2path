use std::{env, io, path::PathBuf};
use v2path_engine::{Session, validate};

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(io::Error::other(
            "Usage: v2path-engine <check|run> <xray.exe> <config.json>",
        ));
    }
    let (core, config) = (PathBuf::from(&args[1]), PathBuf::from(&args[2]));
    match args[0].to_str() {
        Some("check") => validate(&core, &config),
        Some("run") => {
            let mut session = Session::start(&core, &config)?;
            eprintln!("Xray launched. Press Enter to stop.");
            io::stdin().read_line(&mut String::new())?;
            session.stop()
        }
        _ => Err(io::Error::other("Expected check or run")),
    }
}
