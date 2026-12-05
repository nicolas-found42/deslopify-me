//! Studio's desktop entry point.

pub fn run(args: &[String]) -> i32 {
    let draft = match args {
        [] => None,
        [flag] if matches!(flag.as_str(), "-h" | "--help") => {
            return crate::output::finish_help(
                "Usage: deslop [--open FILE]\n\nOpen Deslop Studio to edit a draft and review the result.\nUse --open to start with a UTF-8 text file.\nFor local programmatic editing, see deslop-api --help.\n",
            );
        }
        [flag, path] if flag == "--open" => Some(crate::arguments::path(path)),
        _ => {
            crate::output::print_stderr(format_args!(
                "Run deslop to open Studio, or use deslop --open FILE to load a draft. For the Deslop API, run deslop-api --help."
            ));
            return 2;
        }
    };
    if let Err(error) = crate::battery::active_policy() {
        crate::output::print_stderr(format_args!("Invalid acceptance policy: {error}"));
        return 1;
    }
    match crate::desktop::run_with_draft(draft.as_deref()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}
