#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    use fab_multi_downloader_lib::mcp::bridge;
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == bridge::FLAG)
    {
        std::process::exit(bridge::run());
    }
    fab_multi_downloader_lib::run()
}
