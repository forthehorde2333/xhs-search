fn main() {
    eprintln!("xhs-search-rs {}", env!("CARGO_PKG_VERSION"));
    eprintln!("usage: xhs-search <search|fetch|check|login|--selftest> ...");
    std::process::exit(2);
}
