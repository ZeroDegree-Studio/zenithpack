//! QPK：A 股日线归档无损压缩器。
//!
//! 格式为 QPK1（字节布局见 archive 模块的读写流程），核心为二进制区间编码
//! 叠加上下文局部化残差模型。本文件仅负责命令行分发。

use qpk::archive;
use std::env;

fn usage() {
    eprintln!("usage: qpk encode <plain_daily_dir> <stock_root_dir> <out.qpk> | qpk decode <archive.qpk> <out_dir>");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        usage();
        std::process::exit(1);
    }
    match args[1].as_str() {
        "--help" | "-h" | "help" => usage(),
        "encode" => archive::encode(&args[2], &args[3], &args[4]),
        "decode" => archive::decode(&args[2], &args[3]),
        _ => {
            eprintln!("unknown command");
            std::process::exit(1);
        }
    }
}
