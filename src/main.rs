//! 3F-ZIP 命令行工具

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use zip3f::{compress, extract, TaskSummary};

#[derive(Parser)]
#[command(
    name = "zip3f",
    version,
    about = "3F-ZIP：文件/文件夹压缩与解压工具\n支持格式: zip / tar / tar.gz / tar.bz2 / tar.xz / tar.zst / gz / bz2 / xz / zst / 7z(解压)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 压缩文件或文件夹
    Compress {
        /// 源文件或文件夹
        src: PathBuf,
        /// 输出压缩包路径（不指定时按源名自动生成 .zip）
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// 强制指定格式: zip|tar|tar.gz|tgz|tar.bz2|tar.xz|tar.zst|gz|bz2|xz|zst
        #[arg(short, long)]
        format: Option<String>,
        /// 分卷大小（仅 zip），支持 K/M/G 后缀，如 100M / 2G；不加则不分卷
        #[arg(long)]
        split: Option<String>,
        /// 压缩密码（仅 zip，AES-256）；设置后解压必须输入该密码
        #[arg(short, long)]
        password: Option<String>,
    },
    /// 解压压缩包（按文件头自动识别格式）
    Extract {
        /// 压缩包路径
        archive: PathBuf,
        /// 输出目录（默认：压缩包同目录、去掉扩展名的同名目录）
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// 解压密码（加密 zip / 7z）
        #[arg(short, long)]
        password: Option<String>,
    },
    /// 列出压缩包内容
    List {
        /// 压缩包路径
        archive: PathBuf,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Compress {
            src,
            output,
            format,
            split,
            password,
        } => {
            let split_size = split
                .as_deref()
                .map(parse_size)
                .transpose()
                .context("分卷大小格式无效（示例: 100M / 2G / 104857600）")?;
            if password.as_deref().is_some_and(|p| p.is_empty()) {
                anyhow::bail!("密码不能为空字符串；不加密请去掉 -p 参数");
            }
            print_summary(compress::run_split(
                &src,
                output.as_deref(),
                format.as_deref(),
                split_size,
                password.as_deref(),
            )?)
        }
        Commands::Extract {
            archive,
            output,
            password,
        } => print_summary(extract::run_with_progress_pw(
            &archive,
            output.as_deref(),
            password.as_deref(),
            &std::sync::atomic::AtomicBool::new(false),
            &mut |_| {},
        )?),
        Commands::List { archive } => extract::list(&archive)?,
    }
    Ok(())
}

fn print_summary(s: TaskSummary) {
    println!("{}", s.to_line());
}

/// 解析分卷大小字符串：纯数字=字节；支持 K/M/G 后缀（1024 进制），大小写不敏感
fn parse_size(s: &str) -> anyhow::Result<u64> {
    let s = s.trim();
    let (num, mult) = match s.to_ascii_lowercase().chars().last() {
        Some('k') => (&s[..s.len() - 1], 1024u64),
        Some('m') => (&s[..s.len() - 1], 1024u64 * 1024),
        Some('g') => (&s[..s.len() - 1], 1024u64 * 1024 * 1024),
        _ => (s, 1u64),
    };
    let v: u64 = num.trim().parse()?;
    Ok(v * mult)
}
