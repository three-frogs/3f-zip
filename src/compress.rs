//! 压缩逻辑：一个或多个文件 / 文件夹 → 各主流压缩格式
//!
//! 支持：
//! - 单源（CLI）：`run` / `run_with_progress`
//! - 多源（GUI 拖入多个项目）：`run_multi`
//! - 压缩级别（更快 / 均衡 / 更小）与 ZIP AES-256 密码

use crate::format::Format;
use crate::{cancelled, Level, Progress, TaskSummary};
use anyhow::{bail, Context, Result};
use bzip2::write::BzEncoder;
use bzip2::Compression as BzCompression;
use flate2::write::GzEncoder;
use flate2::Compression as GzCompression;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{absolute, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use walkdir::WalkDir;
use xz2::write::XzEncoder;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};
use zstd::stream::write::Encoder as ZstEncoder;

/// 压缩入口（CLI 用，单源）
pub fn run(src: &Path, output: Option<&Path>, format_override: Option<&str>) -> Result<TaskSummary> {
    run_multi(
        &[src.to_path_buf()],
        output,
        format_override,
        Level::Balanced,
        None,
        None,
        &AtomicBool::new(false),
        &mut |_| {},
    )
}

/// 压缩入口（单源 + 进度，兼容旧调用）
pub fn run_with_progress<F: FnMut(&Progress)>(
    src: &Path,
    output: Option<&Path>,
    format_override: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<TaskSummary> {
    run_multi(
        &[src.to_path_buf()],
        output,
        format_override,
        Level::Balanced,
        None,
        None,
        cancel,
        cb,
    )
}

/// 压缩入口（CLI 用）：单源 + 可选分卷大小 + 可选密码
pub fn run_split(
    src: &Path,
    output: Option<&Path>,
    format_override: Option<&str>,
    split_size: Option<u64>,
    password: Option<&str>,
) -> Result<TaskSummary> {
    run_multi(
        &[src.to_path_buf()],
        output,
        format_override,
        Level::Balanced,
        password,
        split_size,
        &AtomicBool::new(false),
        &mut |_| {},
    )
}

/// 压缩入口（GUI 用）：多源 + 压缩级别 + 密码 + 取消 + 实时进度
/// `split_size`：Some(n) 时按 n 字节分卷（仅 zip；段文件为 `<名>.001/.002…`，单段时输出普通 zip）
pub fn run_multi<F: FnMut(&Progress)>(
    inputs: &[PathBuf],
    output: Option<&Path>,
    format_override: Option<&str>,
    level: Level,
    password: Option<&str>,
    split_size: Option<u64>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<TaskSummary> {
    let started = Instant::now();
    if inputs.is_empty() {
        bail!("没有待压缩的项目");
    }
    for src in inputs {
        if !src.exists() {
            bail!("源路径不存在: {}", src.display());
        }
    }

    // 1. 确定输出路径
    let output = match output {
        Some(p) => p.to_path_buf(),
        None => default_output_path(&inputs[0]),
    };

    // 2. 确定格式：--format 优先，其次输出扩展名，最后按源类型（默认 zip）
    let format = if let Some(f) = format_override {
        parse_format_name(f)?
    } else if let Some(f) = Format::from_extension(&output) {
        f
    } else {
        Format::Zip
    };

    if !format.is_compressible() {
        bail!("格式 {} 仅支持解压，不支持压缩", format.describe());
    }

    // 单文件压缩格式要求恰好一个源且为文件
    if format.is_single_file() {
        if inputs.len() > 1 {
            bail!(
                "格式 {} 只能压缩单个文件；压缩多个文件/文件夹请使用 zip / tar / tar.gz 等归档格式",
                format.describe()
            );
        }
        if inputs[0].is_dir() {
            bail!(
                "格式 {} 只能压缩单个文件；压缩文件夹请使用 zip / tar / tar.gz 等归档格式",
                format.describe()
            );
        }
    }

    // 密码仅 ZIP 支持
    if password.is_some() && format != Format::Zip {
        bail!("设置密码仅支持 ZIP 格式，请切换格式或清空密码");
    }
    // 分卷仅 ZIP 支持
    if split_size.is_some() && format != Format::Zip {
        bail!("分卷压缩仅支持 ZIP 格式，请切换格式或取消分卷");
    }
    if split_size.is_some_and(|n| n == 0) {
        bail!("分卷大小必须大于 0");
    }

    // 输出不能位于待压缩目录内部（防止自递归）
    let out_abs = absolute(&output).context("解析输出路径失败")?;
    for src in inputs {
        if src.is_dir() {
            let src_abs = absolute(src).context("解析源路径失败")?;
            if out_abs.starts_with(&src_abs) && out_abs != src_abs {
                bail!(
                    "输出文件 {} 位于待压缩目录 {} 内部，请将输出放到其他位置",
                    output.display(),
                    src.display()
                );
            }
        }
    }

    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| format!("创建输出目录失败: {}", parent.display()))?;
        }
    }

    // 统计输入规模
    let (files, bytes_in) = count_input_multi(inputs)?;

    match format {
        Format::Zip => {
            if let Some(part) = split_size {
                compress_zip_split(inputs, &output, part, level, password, cancel, cb, files, bytes_in)?;
            } else {
                compress_zip_multi(inputs, &output, level, password, cancel, cb, files, bytes_in)?;
            }
        }
        Format::Tar => compress_tar_multi(inputs, &output, None, level, cancel, cb, files, bytes_in)?,
        Format::TarGz => compress_tar_multi(inputs, &output, Some(InnerCompress::Gz), level, cancel, cb, files, bytes_in)?,
        Format::TarBz2 => compress_tar_multi(inputs, &output, Some(InnerCompress::Bz2), level, cancel, cb, files, bytes_in)?,
        Format::TarXz => compress_tar_multi(inputs, &output, Some(InnerCompress::Xz), level, cancel, cb, files, bytes_in)?,
        Format::TarZst => compress_tar_multi(inputs, &output, Some(InnerCompress::Zst), level, cancel, cb, files, bytes_in)?,
        Format::Gz => compress_single(&inputs[0], &output, SingleAlgo::Gz, level, cancel, cb, files, bytes_in)?,
        Format::Bz2 => compress_single(&inputs[0], &output, SingleAlgo::Bz2, level, cancel, cb, files, bytes_in)?,
        Format::Xz => compress_single(&inputs[0], &output, SingleAlgo::Xz, level, cancel, cb, files, bytes_in)?,
        Format::Zst => compress_single(&inputs[0], &output, SingleAlgo::Zst, level, cancel, cb, files, bytes_in)?,
        Format::SevenZ | Format::Rar => unreachable!("7z / rar 已在前面拦截"),
    }

    if cancelled(cancel) {
        let _ = fs::remove_file(&output);
        bail!("已取消");
    }

    // 分卷：输出位置指向第一段，大小统计所有段
    let (out_display, bytes_out) = if split_size.is_some() {
        let mut total = 0u64;
        let mut first: Option<PathBuf> = None;
        let parent = output.parent().unwrap_or_else(|| Path::new("."));
        let base = output
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        for i in 1..=999 {
            let p = parent.join(format!("{base}.{i:03}"));
            match fs::metadata(&p) {
                Ok(m) => {
                    if first.is_none() {
                        first = Some(p.clone());
                    }
                    total += m.len();
                }
                Err(_) => break,
            }
        }
        match first {
            Some(f) => (f, total),
            None => (output.clone(), fs::metadata(&output).map(|m| m.len()).unwrap_or(0)),
        }
    } else {
        (output.clone(), fs::metadata(&output).map(|m| m.len()).unwrap_or(0))
    };
    Ok(TaskSummary {
        action: "压缩",
        format: format.describe().to_string(),
        input: inputs[0].to_path_buf(),
        output: out_display,
        files,
        bytes_in,
        bytes_out,
        duration: started.elapsed(),
    })
}

/// 默认输出文件名：以第一个源命名 <名字>.zip
fn default_output_path(src: &Path) -> PathBuf {
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".to_string());
    src.parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("{name}.zip"))
}

/// 解析用户 --format 参数
fn parse_format_name(s: &str) -> Result<Format> {
    let s = s.trim().trim_start_matches('.').to_lowercase();
    let with_dot = format!(".{s}");
    Format::from_extension(Path::new(&with_dot))
        .ok_or_else(|| anyhow::anyhow!("未知格式: {s}（支持 zip/tar/tar.gz/tgz/tar.bz2/tar.xz/tar.zst/gz/bz2/xz/zst）"))
}

/// 统计多个输入的文件数与总字节数
fn count_input_multi(inputs: &[PathBuf]) -> Result<(usize, u64)> {
    let mut files = 0usize;
    let mut bytes = 0u64;
    for src in inputs {
        if src.is_dir() {
            for entry in WalkDir::new(src).follow_links(false) {
                let entry = entry.context("遍历目录失败")?;
                if entry.file_type().is_file() {
                    files += 1;
                    bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
                }
            }
        } else {
            files += 1;
            bytes += fs::metadata(src)?.len();
        }
    }
    Ok((files, bytes))
}

// ---------------------------------------------------------------------------
// zip
// ---------------------------------------------------------------------------

fn compress_zip_multi<F: FnMut(&Progress)>(
    inputs: &[PathBuf],
    output: &Path,
    level: Level,
    password: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
    files_total: usize,
    bytes_total: u64,
) -> Result<()> {
    let file = File::create(output)?;
    let mut zw = ZipWriter::new(file);

    // 加密选项（文件用）与普通选项（目录用）
    let plain_opts: SimpleFileOptions = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(level.level() as i64))
        .unix_permissions(0o644);    let enc_opts = match password {
        Some(pw) => plain_opts.with_aes_encryption(zip::AesMode::Aes256, pw),
        None => plain_opts,
    };

    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    for src in inputs {
        let base = src.parent().unwrap_or_else(|| Path::new("."));
        for entry in WalkDir::new(src).follow_links(false) {
            if cancelled(cancel) {
                bail!("已取消");
            }
            let entry = entry.context("遍历目录失败")?;
            let path = entry.path();
            let rel = path
                .strip_prefix(base)
                .with_context(|| format!("无法计算相对路径: {}", path.display()))?
                .to_string_lossy()
                .replace('\\', "/");

            if entry.file_type().is_dir() {
                zw.add_directory(&rel, plain_opts)?;
            } else {
                zw.start_file(&rel, enc_opts)?;
                let mut f = File::open(path).with_context(|| format!("打开文件失败: {}", path.display()))?;
                io::copy(&mut f, &mut zw).with_context(|| format!("写入 {} 失败", path.display()))?;
                let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                files_done += 1;
                bytes_done += len;
            }
            cb(&Progress {
                stage: "压缩中",
                file: rel,
                files_done,
                files_total,
                bytes_done,
                bytes_total,
            });
        }
    }
    zw.finish()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// tar 系列
// ---------------------------------------------------------------------------

enum InnerCompress {
    Gz,
    Bz2,
    Xz,
    Zst,
}

// ---------------------------------------------------------------------------
// zip 分卷（按固定大小切段：<名>.001 / .002 / …）
// ---------------------------------------------------------------------------

fn compress_zip_split<F: FnMut(&Progress)>(
    inputs: &[PathBuf],
    output: &Path,
    part_size: u64,
    level: Level,
    password: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
    files_total: usize,
    bytes_total: u64,
) -> Result<()> {
    // 1. 完整压缩到临时 zip
    let tmp = std::env::temp_dir().join(format!(
        "zip3f-split-src-{}-{}",
        std::process::id(),
        output
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "split.zip".to_string())
    ));
    compress_zip_multi(inputs, &tmp, level, password, cancel, cb, files_total, bytes_total)?;

    let total = fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    // 2. 未超过分卷大小：直接输出普通 zip
    if total <= part_size {
        if let Some(parent) = output.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).ok();
            }
        }
        fs::rename(&tmp, output).context("移动分卷结果失败")?;
        return Ok(());
    }

    // 3. 切段：<输出文件名>.001/.002/…
    let stem = output
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "split.zip".to_string());
    let parent = output.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    fs::create_dir_all(&parent).ok();
    let mut src = File::open(&tmp).context("读取分卷临时文件失败")?;
    let mut buf = vec![0u8; 4 << 20];
    let mut part_idx = 1u32;
    loop {
        let part_path = parent.join(format!("{stem}.{part_idx:03}"));
        let mut out = File::create(&part_path).with_context(|| format!("创建分卷失败: {}", part_path.display()))?;
        let mut written = 0u64;
        let mut eof = false;
        while written < part_size {
            if cancelled(cancel) {
                bail!("已取消");
            }
            let need = ((part_size - written).min(buf.len() as u64)) as usize;
            let n = src.read(&mut buf[..need]).context("读取分卷数据失败")?;
            if n == 0 {
                eof = true;
                break;
            }
            out.write_all(&buf[..n]).context("写入分卷数据失败")?;
            written += n as u64;
        }
        if eof {
            break;
        }
        part_idx += 1;
        if part_idx > 999 {
            bail!("分卷数超过 999 个，请增大分卷大小");
        }
    }
    drop(src);
    let _ = fs::remove_file(&tmp);
    Ok(())
}

fn compress_tar_multi<F: FnMut(&Progress)>(
    inputs: &[PathBuf],
    output: &Path,
    inner: Option<InnerCompress>,
    level: Level,
    cancel: &AtomicBool,
    cb: &mut F,
    files_total: usize,
    bytes_total: u64,
) -> Result<()> {
    let file = File::create(output)?;
    match inner {
        None => {
            tar_into_multi(inputs, file, cancel, cb, files_total, bytes_total)?;
        }
        Some(InnerCompress::Gz) => {
            let enc = GzEncoder::new(file, GzCompression::new(level.level()));
            let w = tar_into_multi(inputs, enc, cancel, cb, files_total, bytes_total)?;
            w.finish()?;
        }
        Some(InnerCompress::Bz2) => {
            let enc = BzEncoder::new(file, BzCompression::new(level.level()));
            let w = tar_into_multi(inputs, enc, cancel, cb, files_total, bytes_total)?;
            w.finish()?;
        }
        Some(InnerCompress::Xz) => {
            let enc = XzEncoder::new(file, level.level());
            let w = tar_into_multi(inputs, enc, cancel, cb, files_total, bytes_total)?;
            w.finish()?;
        }
        Some(InnerCompress::Zst) => {
            let enc = ZstEncoder::new(file, zstd_level(level))?;
            let w = tar_into_multi(inputs, enc, cancel, cb, files_total, bytes_total)?;
            w.finish()?;
        }
    }
    Ok(())
}

/// 将多个源（文件或文件夹）打包为 tar，每个源名作为归档根名，返回内部 writer
fn tar_into_multi<W: Write, F: FnMut(&Progress)>(
    inputs: &[PathBuf],
    writer: W,
    cancel: &AtomicBool,
    cb: &mut F,
    files_total: usize,
    bytes_total: u64,
) -> Result<W> {
    let mut builder = tar::Builder::new(writer);
    builder.follow_symlinks(false);

    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    for src in inputs {
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".to_string());
        if src.is_dir() {
            let base = src.parent().unwrap_or_else(|| Path::new("."));
            for entry in WalkDir::new(src).follow_links(false) {
                if cancelled(cancel) {
                    bail!("已取消");
                }
                let entry = entry.context("遍历目录失败")?;
                let path = entry.path();
                let rel = path
                    .strip_prefix(base)
                    .with_context(|| format!("无法计算相对路径: {}", path.display()))?
                    .to_string_lossy()
                    .replace('\\', "/");

                if entry.file_type().is_dir() {
                    builder
                        .append_dir(&rel, path)
                        .with_context(|| format!("打包目录失败: {}", path.display()))?;
                } else {
                    builder
                        .append_path_with_name(path, &rel)
                        .with_context(|| format!("打包文件失败: {}", path.display()))?;
                    let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    files_done += 1;
                    bytes_done += len;
                }
                cb(&Progress {
                    stage: "压缩中",
                    file: rel,
                    files_done,
                    files_total,
                    bytes_done,
                    bytes_total,
                });
            }
        } else {
            builder
                .append_path_with_name(src, &name)
                .with_context(|| format!("打包文件失败: {}", src.display()))?;
            let len = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
            files_done += 1;
            bytes_done += len;
            cb(&Progress {
                stage: "压缩中",
                file: name,
                files_done,
                files_total,
                bytes_done,
                bytes_total,
            });
        }
    }
    Ok(builder.into_inner()?)
}

/// zstd 级别映射（更快=1 / 均衡=3 / 更小=19）
fn zstd_level(level: Level) -> i32 {
    match level {
        Level::Fast => 1,
        Level::Balanced => 3,
        Level::Small => 19,
    }
}

// ---------------------------------------------------------------------------
// 单文件压缩（gz / bz2 / xz / zst）
// ---------------------------------------------------------------------------

enum SingleAlgo {
    Gz,
    Bz2,
    Xz,
    Zst,
}

fn compress_single<F: FnMut(&Progress)>(
    src: &Path,
    output: &Path,
    algo: SingleAlgo,
    level: Level,
    cancel: &AtomicBool,
    cb: &mut F,
    files_total: usize,
    bytes_total: u64,
) -> Result<()> {
    let mut input = File::open(src).with_context(|| format!("打开文件失败: {}", src.display()))?;
    let out_file = File::create(output)?;
    let mut bytes_done = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    let out_name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());

    // 统一流程：从 enc 拷贝输入并逐块更新进度
    macro_rules! pump {
        ($enc:expr) => {{
            let mut enc = $enc;
            loop {
                if cancelled(cancel) {
                    bail!("已取消");
                }
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                enc.write_all(&buf[..n])?;
                bytes_done += n as u64;
                cb(&Progress {
                    stage: "压缩中",
                    file: out_name.clone(),
                    files_done: 1,
                    files_total,
                    bytes_done,
                    bytes_total,
                });
            }
            enc.finish()?;
        }};
    }

    match algo {
        SingleAlgo::Gz => pump!(GzEncoder::new(out_file, GzCompression::new(level.level()))),
        SingleAlgo::Bz2 => pump!(BzEncoder::new(out_file, BzCompression::new(level.level()))),
        SingleAlgo::Xz => pump!(XzEncoder::new(out_file, level.level())),
        SingleAlgo::Zst => pump!(ZstEncoder::new(out_file, zstd_level(level))?),
    }
    Ok(())
}
