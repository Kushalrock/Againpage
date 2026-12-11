// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `Againpage mcp --url … --key …`: run as an MCP stdio bridge for
    // assistants that can only start a program (Claude Desktop), no window.
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let res = againpage_engine::mcp::bridge_args(&args)
            .and_then(|(url, key)| tauri::async_runtime::block_on(againpage_engine::mcp::stdio_bridge(&url, &key)));
        if let Err(e) = res {
            eprintln!("againpage mcp: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    againpage_lib::run()
}
