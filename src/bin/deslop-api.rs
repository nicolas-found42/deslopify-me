fn main() {
    if let Err(error) = deslopify_me::api::serve_standalone() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
