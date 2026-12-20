use xhs_search_rs::cli::{cmd_check, cmd_fetch, cmd_search, selftest};

#[tokio::main]
async fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let env = std::env::var("XHS_HOME").ok();
    let code = if argv.iter().any(|a| a == "--selftest") {
        selftest()
    } else if argv.first().map(|s| s.as_str()) == Some("search")
        && argv.get(1).map(|s| !s.is_empty()).unwrap_or(false)
    {
        let count = argv
            .get(2)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(20);
        cmd_search(env.as_deref(), &argv[1], count).await
    } else if argv.first().map(|s| s.as_str()) == Some("fetch")
        && argv.get(1).map(|s| !s.is_empty()).unwrap_or(false)
    {
        let i = argv.iter().position(|a| a == "--picks");
        let picks = match i {
            Some(idx) if idx > 0 => argv.get(idx + 1).map(|s| s.as_str()).unwrap_or(""),
            _ => "",
        };
        cmd_fetch(env.as_deref(), &argv[1], picks).await
    } else if argv.first().map(|s| s.as_str()) == Some("check") {
        cmd_check(env.as_deref())
    } else {
        println!("用法:");
        println!("  xhs-search.exe search \"<关键词>\" [条数]");
        println!("  xhs-search.exe fetch <目录> --picks 1,3,5");
        println!("  xhs-search.exe check | --selftest");
        0
    };
    std::process::exit(code);
}
