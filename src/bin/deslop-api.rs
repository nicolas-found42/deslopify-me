use std::{io, io::Write, process::ExitCode};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if let Some(arg) = args.next() {
        if (arg == "-h" || arg == "--help") && args.next().is_none() {
            return match writeln!(
                io::stdout().lock(),
                "Usage: deslop-api\n\nStart the local Deslop editing service.\n\nEnvironment:\n  DESLOP_API_TOKEN  Required secret with at least 32 printable ASCII characters and no spaces\n  DESLOP_API_PORT   TCP port on 127.0.0.1 (default: 17341)"
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("Cannot write help: {error}");
                    ExitCode::from(120)
                }
            };
        }
        eprintln!("Usage: deslop-api. Run deslop-api --help for configuration.");
        return ExitCode::from(2);
    }
    match deslopify_me::api::serve_standalone() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
