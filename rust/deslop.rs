//! Studio's desktop entry point.

pub fn run(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!(
            "Deslop opens Studio without arguments. Editing runs are available through the Deslop API."
        );
        return 2;
    }
    match crate::desktop::run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}
