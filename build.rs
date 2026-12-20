fn main() {
    // При включённой фиче gui программа — графическая: не создаём окно консоли
    // при запуске из проводника. Без фичи программа консольная, и окно нужно.
    if std::env::var("CARGO_FEATURE_GUI").is_ok() {
        println!("cargo:rustc-link-arg=-mwindows");
    }
}