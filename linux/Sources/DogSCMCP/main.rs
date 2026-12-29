//! Standalone stdio MCP entry point. No project is selected implicitly.
use clap::Parser;
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "dogsc-mcp",
    version,
    about = "DogSC · 对指定工程提供本地 MCP 标准输入输出服务"
)]
struct Arguments {
    /// 要打开的 .dogscproject 工程路径
    project: PathBuf,
}

fn main() -> ExitCode {
    match dogsc::mcp::serve(&Arguments::parse().project) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("dogsc-mcp · {e}");
            ExitCode::FAILURE
        }
    }
}
