//! 解压逻辑：magic bytes 自动识别格式并解压到目标目录

use crate::format::{strip_archive_ext, Format};
use crate::{cancelled, Progress, TaskSummary};
use anyhow::{anyhow, bail, Context, Result};
use bzip2::read::BzDecoder;
use flate2::read::GzDecoder;
use std::fs::{self, File};
use std::io::{self, BufRead, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use tar::Archive as TarArchive;
use walkdir::WalkDir;
use xz2::read::XzDecoder;
use zip::write::SimpleFileOptions;
use zstd::stream::read::Decoder as ZstDecoder;

/// 解压入口（CLI 用）
pub fn run(archive: &Path, output: Option<&Path>) -> Result<TaskSummary> {
    run_with_progress_pw(archive, output, None, &AtomicBool::new(false), &mut |_| {})
}

/// 解压入口（GUI 用）：额外支持取消标志与实时进度回调
pub fn run_with_progress<F: FnMut(&Progress)>(
    archive: &Path,
    output: Option<&Path>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<TaskSummary> {
    run_with_progress_pw(archive, output, None, cancel, cb)
}

/// 解压入口（带密码）：用于加密 zip / 7z / rar
/// 自动识别并合并分卷（xxx.zip.001 等）
pub fn run_with_progress_pw<F: FnMut(&Progress)>(
    archive: &Path,
    output: Option<&Path>,
    password: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<TaskSummary> {
    // 分卷：合并到临时文件后按普通压缩包处理，结束时删除临时文件
    let mut tmp_guard: Option<PathBuf> = None;
    let resolved = if let Some(parts) = resolve_split(archive)? {
        if parts.len() < 2 {
            bail!("分卷不完整：仅找到 {} 段", parts.len());
        }
        let tmp = merge_split(&parts)?;
        tmp_guard = Some(tmp.clone());
        tmp
    } else {
        archive.to_path_buf()
    };
    // 分卷未指定输出目录时：用分卷基础名（big-src.zip.001 → big-src）
    let output = if tmp_guard.is_some() && output.is_none() {
        let fname = archive
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let stripped = strip_archive_ext(&strip_split_ext(&fname));
        let parent = archive.parent().unwrap_or_else(|| Path::new("."));
        Some(if stripped.is_empty() {
            parent.join("extracted")
        } else {
            parent.join(stripped)
        })
    } else {
        output.map(|p| p.to_path_buf())
    };
    let result = run_with_progress_pw_inner(&resolved, output.as_deref(), password, cancel, cb);
    if let Some(t) = tmp_guard {
        let _ = fs::remove_file(t);
    }
    result
}

/// 解压核心逻辑（archive 已为分卷合并后的完整文件）
fn run_with_progress_pw_inner<F: FnMut(&Progress)>(
    archive: &Path,
    output: Option<&Path>,
    password: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<TaskSummary> {
    let started = Instant::now();
    if !archive.exists() {
        bail!("压缩包不存在: {}", archive.display());
    }
    let format = Format::detect(archive)?;

    let output = match output {
        Some(p) => p.to_path_buf(),
        None => default_output_dir(archive, format),
    };

    let (files, bytes_out) = match format {
        Format::Zip => extract_zip(archive, &output, password, cancel, cb)?,
        Format::SevenZ => extract_7z(archive, &output, password, cancel, cb)?,
        Format::Rar => extract_rar(archive, &output, password, cancel, cb)?,
        Format::Tar => extract_tar_path(archive, &output, cancel, cb)?,
        // 压缩 tar 流：先解压外层，判断是否为 tar
        Format::TarGz | Format::Gz => extract_compressed_stream(archive, &output, StreamAlgo::Gz, format, cancel, cb)?,
        Format::TarBz2 | Format::Bz2 => extract_compressed_stream(archive, &output, StreamAlgo::Bz2, format, cancel, cb)?,
        Format::TarXz | Format::Xz => extract_compressed_stream(archive, &output, StreamAlgo::Xz, format, cancel, cb)?,
        Format::TarZst | Format::Zst => extract_compressed_stream(archive, &output, StreamAlgo::Zst, format, cancel, cb)?,
    };

    if cancelled(cancel) {
        // 取消时清理可能已产生的输出，避免残留半成品
        if output.is_dir() {
            let _ = fs::remove_dir_all(&output);
        } else if output.exists() {
            let _ = fs::remove_file(&output);
        }
        bail!("已取消");
    }

    let bytes_in = fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
    Ok(TaskSummary {
        action: "解压",
        format: format.describe().to_string(),
        input: archive.to_path_buf(),
        output,
        files,
        bytes_in,
        bytes_out,
        duration: started.elapsed(),
    })
}

/// 密码错误的标准提示（GUI / CLI 据此识别，支持重新输入重试）
pub const WRONG_PASSWORD_MSG: &str = "密码错误，请重新输入";

/// 压缩包已加密但本次没有提供密码
pub const NEED_PASSWORD_MSG: &str = "需要密码：该压缩包已加密";

/// 把 zip crate 的「密码相关」错误统一成上面两条提示，其余原样包装
fn zip_password_error(e: zip::result::ZipError, index: usize) -> anyhow::Error {
    let text = e.to_string().to_lowercase();
    if matches!(e, zip::result::ZipError::InvalidPassword) || text.contains("invalid password") {
        anyhow!(WRONG_PASSWORD_MSG)
    } else if text.contains("password required")
        || text.contains("password is required")
        || text.contains("no password")
    {
        anyhow!(NEED_PASSWORD_MSG)
    } else {
        anyhow!("读取 zip 条目 {index} 失败: {e}")
    }
}

/// 判断文件名是否为分卷段（形如 `xxx.zip.001` 的三位数字后缀）
fn split_part_name(fname: &str) -> Option<(String, u32)> {
    let (stem, ext) = fname.rsplit_once('.')?;
    if ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit()) {
        Some((stem.to_string(), ext.parse().ok()?))
    } else {
        None
    }
}

/// 去掉分卷数字后缀（xxx.zip.001 → xxx.zip）；非分卷返回原名
pub fn strip_split_ext(name: &str) -> String {
    if let Some((stem, ext)) = name.rsplit_once('.') {
        if ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit()) {
            return stem.to_string();
        }
    }
    name.to_string()
}

/// 识别分卷组：若文件是 `xxx.zip.001` 形式，返回该组全部有序段
/// （从 `.001` 起连续收集；任意打开某一段都能解析整组）。非分卷返回 None。
/// 若确认是分卷但段不连续（拷漏了中间段），返回明确错误。
pub fn resolve_split(archive: &Path) -> Result<Option<Vec<PathBuf>>> {
    let fname = archive
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let Some((stem, _)) = split_part_name(&fname) else {
        return Ok(None);
    };
    let dir = archive.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    // 从 .001 起收集连续段；遇到缺失时向后探测 3 个，若存在更高段则说明中间缺段
    let mut present = Vec::new();
    let mut i = 1u32;
    while i <= 999 {
        let p = dir.join(format!("{stem}.{i:03}"));
        if p.exists() {
            present.push(i);
            i += 1;
        } else {
            let mut found_higher = false;
            let mut j = i + 1;
            while j <= (i + 3).min(999) {
                if dir.join(format!("{stem}.{j:03}")).exists() {
                    found_higher = true;
                    break;
                }
                j += 1;
            }
            if found_higher {
                bail!("分卷不完整，缺少段: {stem}.{i:03}");
            }
            break;
        }
    }
    if present.is_empty() {
        return Ok(None);
    }
    if present[0] != 1 {
        bail!("分卷缺少第 1 段: {stem}.001");
    }
    Ok(Some(
        present
            .iter()
            .map(|i| dir.join(format!("{stem}.{i:03}")))
            .collect(),
    ))
}

/// 将分卷按顺序合并到临时文件（zip 等归档的中央目录在末尾，必须合并才能解析）。
/// 返回临时文件路径；调用方负责在完成后删除。
fn merge_split(parts: &[PathBuf]) -> Result<PathBuf> {
    if parts.is_empty() {
        bail!("分卷列表为空");
    }
    let stem = parts[0]
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "split.zip".to_string());
    let base = stem
        .rsplit_once('.')
        .map(|(s, _)| s.to_string())
        .unwrap_or(stem.clone());
    // base = "xxx.zip"；临时文件也用该扩展名，保证格式识别正确
    let tmp = std::env::temp_dir().join(format!(
        "zip3f-split-{}-{}",
        std::process::id(),
        base
    ));
    let mut out = File::create(&tmp).with_context(|| format!("创建分卷合并临时文件失败: {}", tmp.display()))?;
    for p in parts {
        let mut f = File::open(p).with_context(|| format!("读取分卷失败: {}", p.display()))?;
        io::copy(&mut f, &mut out).with_context(|| format!("合并分卷失败: {}", p.display()))?;
    }
    Ok(tmp)
}

/// 判断错误是否为「密码错误」：zip（InvalidPassword）、7z（MaybeBadPassword）、rar（Wrong password）
pub fn is_wrong_password(e: &anyhow::Error) -> bool {
    for cause in e.chain() {
        if let Some(ze) = cause.downcast_ref::<zip::result::ZipError>() {
            if matches!(ze, zip::result::ZipError::InvalidPassword) {
                return true;
            }
        }
        if let Some(se) = cause.downcast_ref::<sevenz_rust::Error>() {
            if matches!(se, sevenz_rust::Error::MaybeBadPassword(_)) {
                return true;
            }
        }
        let s = cause.to_string().to_lowercase();
        if s.contains("密码错误")
            || s.contains("password is incorrect")
            || s.contains("wrong password")
            || s.contains("incorrect password")
        {
            return true;
        }
    }
    false
}

/// 默认输出目录：压缩包所在目录下、去掉压缩扩展名后的同名目录
fn default_output_dir(archive: &Path, format: Format) -> PathBuf {
    let parent = archive.parent().unwrap_or_else(|| Path::new("."));
    let name = archive
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "extracted".to_string());

    // 单文件压缩格式：解压结果是一个文件，默认输出到「去扩展名」的路径（父目录 + 新文件名）
    if format.is_single_file() {
        let stripped = strip_archive_ext(&name);
        if stripped.is_empty() {
            return parent.join("extracted");
        }
        return parent.join(stripped);
    }

    let stripped = strip_archive_ext(&name);
    let dir = if stripped.is_empty() {
        "extracted".to_string()
    } else {
        stripped
    };
    parent.join(dir)
}

// ---------------------------------------------------------------------------
// zip
// ---------------------------------------------------------------------------

fn extract_zip<F: FnMut(&Progress)>(
    archive: &Path,
    dest: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<(usize, u64)> {
    // 第一遍：读取条目清单与总量（by_index_raw 不解密，可读加密包元数据）
    let file = File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file).context("读取 zip 失败")?;
    let mut items: Vec<(String, bool, u64)> = Vec::new();
    let mut files_total = 0usize;
    let mut bytes_total = 0u64;
    for i in 0..zip.len() {
        let entry = zip
            .by_index_raw(i)
            .with_context(|| format!("读取 zip 条目 {i} 失败"))?;
        let name = crate::decode_zip_name(entry.name_raw());
        let is_dir = entry.is_dir();
        let size = if is_dir { 0 } else { entry.size() };
        if !is_dir {
            files_total += 1;
            bytes_total += size;
        }
        items.push((name, is_dir, size));
    }
    drop(zip);

    // 第二遍：逐个解压并回报进度（加密条目需密码）
    let mut zip = zip::ZipArchive::new(File::open(archive)?).context("读取 zip 失败")?;
    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    for (i, (name, is_dir, size)) in items.iter().enumerate() {
        if cancelled(cancel) {
            bail!("已取消");
        }
        let mut entry = if let Some(pw) = password {
            zip.by_index_with_options(
                i,
                zip::read::ZipReadOptions::new().password(Some(pw.as_bytes())),
            )
            .map_err(|e| zip_password_error(e, i))?
        } else {
            zip.by_index(i).map_err(|e| zip_password_error(e, i))?
        };
        let target = safe_join(dest, name)?;

        if *is_dir {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).with_context(|| format!("创建目录失败: {}", parent.display()))?;
            }
            let mut out = File::create(&target).with_context(|| format!("创建文件失败: {}", target.display()))?;
            io::copy(&mut entry, &mut out).map_err(|e| {
                let ae = anyhow!("解压 {} 失败: {e}", name);
                if is_wrong_password(&ae) {
                    anyhow!(WRONG_PASSWORD_MSG)
                } else {
                    ae
                }
            })?;
            files_done += 1;
            bytes_done += size;
        }
        cb(&Progress {
            stage: "解压中",
            file: name.clone(),
            files_done,
            files_total,
            bytes_done,
            bytes_total,
        });
    }
    Ok((files_done, bytes_done))
}

// ---------------------------------------------------------------------------
// 7z（sevenz-rust 纯 Rust 解压）
// ---------------------------------------------------------------------------

fn extract_7z<F: FnMut(&Progress)>(
    archive: &Path,
    dest: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<(usize, u64)> {
    fs::create_dir_all(dest).with_context(|| format!("创建目录失败: {}", dest.display()))?;
    let pw = match password {
        Some(p) => sevenz_rust::Password::from(p),
        None => sevenz_rust::Password::empty(),
    };

    // 第一遍：统计条目
    let reader =
        sevenz_rust::SevenZReader::open(archive, pw.clone()).map_err(|e| anyhow!("读取 7z 失败: {e}"))?;
    let entries = reader.archive().files.clone();
    let mut files_total = 0usize;
    let mut bytes_total = 0u64;
    for e in &entries {
        if e.has_stream() {
            files_total += 1;
            bytes_total += e.size();
        }
    }
    drop(reader);

    // 第二遍：逐条解压（回调进度，内部用默认写出逻辑）
    let archive_str = archive.to_string_lossy().to_string();
    let dest_str = dest.to_path_buf();
    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    let mut cancelled_by_user = false;
    sevenz_rust::decompress_with_extract_fn_and_password(
        File::open(archive_str)?,
        &dest_str,
        pw,
        |entry, reader, dest| {
            if cancelled(cancel) {
                cancelled_by_user = true;
                return Ok(false);
            }
            let name = entry.name().to_string();
            if entry.has_stream() {
                files_done += 1;
                bytes_done += entry.size();
            }
            cb(&Progress {
                stage: "解压中",
                file: name,
                files_done,
                files_total,
                bytes_done,
                bytes_total,
            });
            sevenz_rust::default_entry_extract_fn(entry, reader, dest)
        },
    )
    .map_err(|e| {
        if matches!(&e, sevenz_rust::Error::MaybeBadPassword(_)) {
            anyhow!(WRONG_PASSWORD_MSG)
        } else {
            anyhow!("解压 7z 失败: {e}")
        }
    })?;
    if cancelled_by_user {
        bail!("已取消");
    }
    Ok((files_done, bytes_done))
}

// ---------------------------------------------------------------------------
// rar（使用 7-Zip 引擎：7z.exe 官方支持 RAR 解压，但不能创建 RAR）
// ---------------------------------------------------------------------------

/// 定位 7z.exe：环境变量 SEVEN_ZIP → 程序目录（7z\7z.exe / 7z.exe）→ 开发目录 tools\7z.exe
fn find_7z() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SEVEN_ZIP") {
        if !p.trim().is_empty() {
            let b = PathBuf::from(p.trim());
            if b.is_file() {
                return Some(b);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [dir.join("7z").join("7z.exe"), dir.join("7z.exe")] {
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools").join("7z.exe");
    if dev.is_file() {
        return Some(dev);
    }
    None
}

/// 7z.exe 列出的条目
struct SevenZipItem {
    path: String,
    size: u64,
    is_dir: bool,
}

/// 运行 7z 并返回 (stdout, 成功与否)
fn run_7z_capture(seven: &Path, args: &[String]) -> Result<(String, bool)> {
    let out = std::process::Command::new(seven)
        .args(args)
        .output()
        .with_context(|| format!("运行 7-Zip 失败: {}", seven.display()))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    Ok((text, out.status.success()))
}

/// 用 7z l -slt 解析 RAR 条目（文件名 / 大小 / 目录 / 加密）
fn sevenz_list(archive: &Path, password: Option<&str>) -> Result<(Vec<SevenZipItem>, bool)> {
    let seven = find_7z().context(
        "未找到 7-Zip（7z.exe）。RAR 解压需要 7-Zip 引擎：请将 7z.exe 与 7z.dll 放到程序目录，或设置环境变量 SEVEN_ZIP 指向 7z.exe",
    )?;
    let mut args = vec!["l".to_string(), "-slt".to_string()];
    if let Some(pw) = password {
        args.push(format!("-p{pw}"));
    }
    args.push(archive.to_string_lossy().to_string());
    let (text, ok) = run_7z_capture(&seven, &args)?;
    if !ok {
        bail!("7-Zip 读取 RAR 失败（可能密码错误或文件损坏）");
    }
    let mut items = Vec::new();
    let mut encrypted = false;
    let mut cur: Option<(String, u64, bool)> = None; // (path, size, is_dir)
    let mut first_path = true; // 首个 Path 是归档自身信息段，跳过
    // 7-Zip 输出以 \r 分隔行（无 \n）
    for raw in text.split('\r') {
        let line = raw.trim();
        if let Some(v) = line.strip_prefix("Path = ") {
            let p = v.trim();
            if first_path {
                first_path = false;
                continue;
            }
            if let Some((op, size, dir)) = cur.take() {
                items.push(SevenZipItem { path: op, size, is_dir: dir });
            }
            cur = Some((p.to_string(), 0, false));
        } else if let Some(v) = line.strip_prefix("Size = ") {
            if let Some(c) = &mut cur {
                c.1 = v.trim().parse().unwrap_or(0);
            }
        } else if let Some(v) = line.strip_prefix("Attributes = ") {
            if let Some(c) = &mut cur {
                c.2 = v.contains('D');
            }
        } else if let Some(v) = line.strip_prefix("Encrypted = ") {
            if v.trim() == "+" {
                encrypted = true;
            }
        }
    }
    if let Some((path, size, dir)) = cur.take() {
        items.push(SevenZipItem { path, size, is_dir: dir });
    }
    Ok((items, encrypted))
}

/// RAR 解压：7z x -bsp1 实时进度（百分比）+ 取消支持
fn extract_rar<F: FnMut(&Progress)>(
    archive: &Path,
    dest: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<(usize, u64)> {
    let seven = find_7z().context(
        "未找到 7-Zip（7z.exe）。RAR 解压需要 7-Zip 引擎：请将 7z.exe 与 7z.dll 放到程序目录，或设置环境变量 SEVEN_ZIP 指向 7z.exe",
    )?;

    // 第一遍：统计（7z l -slt）
    let (items, _) = sevenz_list(archive, password)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count();
    let bytes_total: u64 = items.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();

    fs::create_dir_all(dest).with_context(|| format!("创建目录失败: {}", dest.display()))?;

    // 第二遍：解压（-bsp1 输出百分比进度到 stdout）
    let mut args = vec![
        "x".to_string(),
        "-y".to_string(),
        "-bsp1".to_string(),
    ];
    if let Some(pw) = password {
        args.push(format!("-p{pw}"));
    }
    args.push(format!("-o{}", dest.display()));
    args.push(archive.to_string_lossy().to_string());

    let mut child = std::process::Command::new(&seven)
        .args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .with_context(|| format!("启动 7-Zip 失败: {}", seven.display()))?;

    let stdout = child.stdout.take().context("读取 7-Zip 输出失败")?;
    let mut reader = std::io::BufReader::new(stdout);
    // 7-Zip 的输出以 \r 分隔行（无 \n），需按 \r 分段读取
    let mut files_done = 0usize;
    let mut killed = false;
    let mut ok_flag = false;
    let mut buf: Vec<u8> = Vec::new();
    loop {
        if cancelled(cancel) {
            let _ = child.kill();
            killed = true;
            break;
        }
        buf.clear();
        let n = reader
            .read_until(b'\r', &mut buf)
            .context("读取 7-Zip 输出失败")?;
        if n == 0 {
            break;
        }
        let t = String::from_utf8_lossy(&buf).trim().to_string();
        if t.ends_with('%') {
            // 进度百分比行，如 " 37%"
            if let Some(p) = t.trim_end_matches('%').trim().parse::<f64>().ok() {
                let bytes_done = (bytes_total as f64 * p / 100.0) as u64;
                cb(&Progress {
                    stage: "解压中",
                    file: "解压中…".to_string(),
                    files_done,
                    files_total,
                    bytes_done,
                    bytes_total,
                });
            }
        } else if t == "Everything is Ok" {
            ok_flag = true;
        }
    }
    let status = child.wait().context("等待 7-Zip 退出失败")?;
    // 读 stderr 以区分「密码错误」与「文件损坏」
    let mut stderr_text = String::new();
    if let Some(mut se) = child.stderr.take() {
        let _ = se.read_to_string(&mut stderr_text);
    }
    if killed {
        bail!("已取消");
    }
    if !status.success() || !ok_flag {
        let lower = stderr_text.to_lowercase();
        if lower.contains("wrong password") || lower.contains("incorrect password") {
            bail!("{}", WRONG_PASSWORD_MSG);
        }
        // 7z 对错误密码 / 损坏文件会非零退出且不输出 Everything is Ok
        bail!("RAR 解压失败（可能密码错误或文件损坏）");
    }
    // 7z 成功（Everything is Ok）即全部条目解出
    files_done = files_total;
    let bytes_done: u64 = items
        .iter()
        .filter(|i| !i.is_dir)
        .map(|i| i.size)
        .sum();
    cb(&Progress {
        stage: "完成",
        file: String::new(),
        files_done,
        files_total,
        bytes_done,
        bytes_total: bytes_done,
    });
    Ok((files_done, bytes_done))
}

// ---------------------------------------------------------------------------
// tar（两遍：先统计，再解包）
// ---------------------------------------------------------------------------

fn extract_tar_path<F: FnMut(&Progress)>(
    archive: &Path,
    dest: &Path,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<(usize, u64)> {
    // 第一遍：读取条目清单
    let mut archive1 = tar::Archive::new(File::open(archive)?);
    archive1.set_preserve_permissions(false);
    archive1.set_preserve_mtime(true);
    let mut items: Vec<(String, bool, u64)> = Vec::new();
    let mut files_total = 0usize;
    let mut bytes_total = 0u64;
    for entry in archive1.entries().context("读取 tar 条目失败")? {
        let entry = entry.context("读取 tar 条目失败")?;
        let path = entry.path().context("读取 tar 路径失败")?.to_string_lossy().to_string();
        if path_is_unsafe(&path) {
            bail!("归档包含非法路径（路径穿越）: {path}");
        }
        let is_dir = entry.header().entry_type().is_dir();
        let size = if is_dir { 0 } else { entry.header().size()? };
        if !is_dir {
            files_total += 1;
            bytes_total += size;
        }
        items.push((path, is_dir, size));
    }

    // 第二遍：实际解包
    fs::create_dir_all(dest).with_context(|| format!("创建目录失败: {}", dest.display()))?;
    let mut archive2 = tar::Archive::new(File::open(archive)?);
    archive2.set_preserve_permissions(false);
    archive2.set_preserve_mtime(true);
    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    for (i, entry) in archive2.entries().context("读取 tar 条目失败")?.enumerate() {
        if cancelled(cancel) {
            bail!("已取消");
        }
        let mut entry = entry.context("读取 tar 条目失败")?;
        let (path, is_dir, size) = items.get(i).cloned().unwrap_or_else(|| (String::new(), false, 0));
        entry
            .unpack_in(dest)
            .with_context(|| format!("解压条目失败: {path}"))?;
        if !is_dir {
            files_done += 1;
            bytes_done += size;
        }
        cb(&Progress {
            stage: "解压中",
            file: path,
            files_done,
            files_total,
            bytes_done,
            bytes_total,
        });
    }
    Ok((files_done, bytes_done))
}

// ---------------------------------------------------------------------------
// 压缩流（gz/bz2/xz/zst）：先解外层，内容为 tar 则解包，否则按单文件输出
// ---------------------------------------------------------------------------

enum StreamAlgo {
    Gz,
    Bz2,
    Xz,
    Zst,
}

fn extract_compressed_stream<F: FnMut(&Progress)>(
    archive: &Path,
    output: &Path,
    algo: StreamAlgo,
    format: Format,
    cancel: &AtomicBool,
    cb: &mut F,
) -> Result<(usize, u64)> {
    let file = File::open(archive)?;
    let mut reader: Box<dyn Read> = match algo {
        StreamAlgo::Gz => Box::new(GzDecoder::new(file)),
        StreamAlgo::Bz2 => Box::new(BzDecoder::new(file)),
        StreamAlgo::Xz => Box::new(XzDecoder::new(file)),
        StreamAlgo::Zst => Box::new(ZstDecoder::new(file)?),
    };

    // 把解压结果落到临时文件（逐块更新进度；总量未知 → 仅文件数）
    let tmp = temp_path(archive, "dec");
    let target_name = strip_archive_ext(
        &archive
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "extracted".to_string()),
    );
    {
        let mut out = File::create(&tmp)?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut bytes_done = 0u64;
        loop {
            if cancelled(cancel) {
                bail!("已取消");
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            bytes_done += n as u64;
            cb(&Progress {
                stage: "解压外层流",
                file: target_name.clone(),
                files_done: 0,
                files_total: 0,
                bytes_done,
                bytes_total: 0,
            });
        }
    }

    let is_tar = {
        use std::io::{Seek, SeekFrom};
        let mut f = File::open(&tmp)?;
        f.seek(SeekFrom::Start(257))?;
        let mut buf = [0u8; 5];
        f.read_exact(&mut buf).is_ok() && &buf == b"ustar"
    };

    if is_tar {
        // 归档内是 tar → 解包到输出目录
        fs::create_dir_all(output)?;
        let (files, bytes_out) = extract_tar_path(&tmp, output, cancel, cb)?;
        fs::remove_file(&tmp)?;
        Ok((files, bytes_out))
    } else {
        // 单文件压缩 → 解压结果为单个文件
        let target = if output.is_dir() {
            // 调用方可能给了目录
            output.join(strip_archive_ext(
                &archive
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "extracted".to_string()),
            ))
        } else {
            output.to_path_buf()
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&tmp, &target).with_context(|| format!("写出解压结果失败: {}", target.display()))?;
        let bytes_out = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
        let _ = format;
        Ok((1, bytes_out))
    }
}

// ---------------------------------------------------------------------------
// list：列出归档内容
// ---------------------------------------------------------------------------

pub fn list(archive: &Path) -> Result<()> {
    if !archive.exists() {
        bail!("压缩包不存在: {}", archive.display());
    }
    let format = Format::detect(archive)?;
    println!("格式: {} | 文件: {}", format.describe(), archive.display());

    match format {
        Format::Zip => list_zip(archive)?,
        Format::Tar => list_tar(File::open(archive)?)?,
        Format::TarGz => list_tar(GzDecoder::new(File::open(archive)?))?,
        Format::TarBz2 => list_tar(BzDecoder::new(File::open(archive)?))?,
        Format::TarXz => list_tar(XzDecoder::new(File::open(archive)?))?,
        Format::TarZst => list_tar(ZstDecoder::new(File::open(archive)?)?)?,
        Format::SevenZ => {
            println!("7z 归档暂不支持内容列表，可直接使用 extract 解压");
        }
        Format::Rar => {
            let (items, encrypted) = sevenz_list(archive, None)?;
            let mut files = 0usize;
            for it in &items {
                let kind = if it.is_dir { "dir " } else { "file" };
                println!("{kind}\t{:>10}\t{}", it.size, it.path);
                if !it.is_dir {
                    files += 1;
                }
            }
            println!(
                "共 {files} 个文件{}",
                if encrypted { "（已加密）" } else { "" }
            );
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            let size = fs::metadata(archive)?.len();
            let name = archive
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let out_name = strip_archive_ext(&name);
            println!("{out_name}\t(单文件压缩，压缩大小 {} 字节)", size);
        }
    }
    Ok(())
}

fn list_zip(archive: &Path) -> Result<()> {
    let file = File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file).context("读取 zip 失败")?;
    let mut total: u64 = 0;
    let mut files = 0usize;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = crate::decode_zip_name(entry.name_raw());
        let kind = if entry.is_dir() { "dir " } else { "file" };
        let size = if entry.is_dir() { 0 } else { entry.size() };
        total += size;
        if !entry.is_dir() {
            files += 1;
        }
        println!("{kind}\t{size:>12}\t{name}");
    }
    println!("共 {files} 个文件，解压后约 {total} 字节");
    Ok(())
}

fn list_tar<R: Read>(reader: R) -> Result<()> {
    let mut archive = tar::Archive::new(reader);
    let mut total: u64 = 0;
    let mut files = 0usize;
    for entry in archive.entries()? {
        let entry = entry?;
        let kind = if entry.header().entry_type().is_dir() {
            "dir "
        } else {
            "file"
        };
        let size = entry.header().size()?;
        if !entry.header().entry_type().is_dir() {
            total += size;
            files += 1;
        }
        println!("{kind}\t{size:>12}\t{}", entry.path()?.display());
    }
    println!("共 {files} 个文件，解压后约 {total} 字节");
    Ok(())
}

// ---------------------------------------------------------------------------
// 工具函数
// ---------------------------------------------------------------------------

/// 安全拼接解压目标路径：拒绝绝对路径、盘符前缀、父目录穿越
fn safe_join(base: &Path, name: &str) -> Result<PathBuf> {
    if path_is_unsafe(name) {
        bail!("归档包含非法路径（路径穿越）: {name}");
    }
    let p = Path::new(name);
    Ok(base.join(p))
}

/// 判断路径是否含不安全组件（绝对路径 / .. / 盘符 / UNC）
fn path_is_unsafe(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    let p = Path::new(&normalized);
    p.is_absolute()
        || p.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

/// 生成同目录临时文件路径
fn temp_path(archive: &Path, tag: &str) -> PathBuf {
    let parent = archive.parent().unwrap_or_else(|| Path::new("."));
    let name = archive
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".to_string());
    let pid = std::process::id();
    parent.join(format!(".{name}.{tag}.{pid}.tmp"))
}

// ---------------------------------------------------------------------------
// preview：解压前的内容预览（目录树 + 包信息）
// ---------------------------------------------------------------------------

use crate::PreviewNode;

/// 压缩包预览信息（供 GUI 解压前展示）
#[derive(Debug, Clone)]
pub struct ArchiveInfo {
    pub format: Format,
    /// 压缩包文件大小
    pub size: u64,
    /// 文件数（不含目录）
    pub files: usize,
    /// 解压后总大小
    pub bytes: u64,
    /// 加密状态：Some(true)=已加密 / Some(false)=未加密 / None=未知
    pub encrypted: Option<bool>,
    /// 内容目录树
    pub tree: Vec<PreviewNode>,
}

/// 读取压缩包内容清单并构建预览树
pub fn preview(archive: &Path) -> Result<ArchiveInfo> {
    if !archive.exists() {
        bail!("压缩包不存在: {}", archive.display());
    }
    // 分卷：合并到临时文件后预览，结束时删除
    let mut tmp_guard: Option<PathBuf> = None;
    let resolved = if let Some(parts) = resolve_split(archive)? {
        if parts.len() < 2 {
            bail!("分卷不完整：仅找到 {} 段", parts.len());
        }
        let tmp = merge_split(&parts)?;
        tmp_guard = Some(tmp.clone());
        tmp
    } else {
        archive.to_path_buf()
    };
    let result = preview_inner(&resolved);
    if let Some(t) = tmp_guard {
        let _ = fs::remove_file(t);
    }
    result
}

fn preview_inner(archive: &Path) -> Result<ArchiveInfo> {
    let format = Format::detect(archive)?;
    let size = fs::metadata(archive).map(|m| m.len()).unwrap_or(0);

    let (files, bytes, encrypted, tree) = match format {
        Format::Zip => preview_zip(archive)?,
        Format::SevenZ => preview_7z(archive)?,
        Format::Rar => preview_rar(archive)?,
        Format::Tar => preview_tar(File::open(archive)?)?,
        Format::TarGz => preview_tar(GzDecoder::new(File::open(archive)?))?,
        Format::TarBz2 => preview_tar(BzDecoder::new(File::open(archive)?))?,
        Format::TarXz => preview_tar(XzDecoder::new(File::open(archive)?))?,
        Format::TarZst => preview_tar(ZstDecoder::new(File::open(archive)?)?)?,
        // 单文件压缩：预览为一个文件节点
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            let name = archive
                .file_name()
                .map(|n| strip_archive_ext(&n.to_string_lossy().to_string()))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "extracted".to_string());
            let mut node = PreviewNode::file(name, 0);
            node.size = size;
            (1usize, size, Some(false), vec![node])
        }
    };

    Ok(ArchiveInfo {
        format,
        size,
        files,
        bytes,
        encrypted,
        tree,
    })
}

/// 将条目路径插入目录树（按 '/' 分段）
fn tree_insert(root: &mut Vec<PreviewNode>, path: &str, is_dir: bool, size: u64) {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if parts.is_empty() {
        return;
    }
    let mut level: &mut Vec<PreviewNode> = root;
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        if last {
            if let Some(n) = level.iter_mut().find(|n| n.name == *part) {
                if is_dir {
                    n.is_dir = true;
                } else if !n.is_dir {
                    n.size = size;
                }
            } else {
                let node = if is_dir {
                    PreviewNode::dir(*part)
                } else {
                    PreviewNode::file(*part, size)
                };
                level.push(node);
            }
        } else {
            let idx = level.iter().position(|n| n.is_dir && n.name == *part);
            let children = match idx {
                Some(i) => &mut level[i].children,
                None => {
                    level.push(PreviewNode::dir(*part));
                    let i = level.len() - 1;
                    &mut level[i].children
                }
            };
            level = children;
        }
    }
}

fn preview_zip(archive: &Path) -> Result<(usize, u64, Option<bool>, Vec<PreviewNode>)> {
    let file = File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file).context("读取 zip 失败")?;
    let mut tree: Vec<PreviewNode> = Vec::new();
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut encrypted = false;
    for i in 0..zip.len() {
        // by_index_raw 不解密，可读取加密包的条目元数据
        let entry = zip
            .by_index_raw(i)
            .with_context(|| format!("读取 zip 条目 {i} 失败"))?;
        let name = crate::decode_zip_name(entry.name_raw());
        let is_dir = entry.is_dir();
        let size = if is_dir { 0 } else { entry.size() };
        if entry.encrypted() {
            encrypted = true;
        }
        if !is_dir {
            files += 1;
            bytes += size;
        }
        tree_insert(&mut tree, &name, is_dir, size);
    }
    for n in &mut tree {
        n.aggregate();
    }
    Ok((files, bytes, Some(encrypted), tree))
}

fn preview_tar<R: Read>(reader: R) -> Result<(usize, u64, Option<bool>, Vec<PreviewNode>)> {
    let mut archive = tar::Archive::new(reader);
    let mut tree: Vec<PreviewNode> = Vec::new();
    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in archive.entries().context("读取 tar 条目失败")? {
        let entry = entry.context("读取 tar 条目失败")?;
        let path = entry.path().context("读取 tar 路径失败")?.to_string_lossy().to_string();
        let is_dir = entry.header().entry_type().is_dir();
        let size = if is_dir { 0 } else { entry.header().size()? };
        if !is_dir {
            files += 1;
            bytes += size;
        }
        tree_insert(&mut tree, &path, is_dir, size);
    }
    for n in &mut tree {
        n.aggregate();
    }
    Ok((files, bytes, Some(false), tree))
}

fn preview_7z(archive: &Path) -> Result<(usize, u64, Option<bool>, Vec<PreviewNode>)> {
    // 尝试无密码打开：成功 → 未加密；失败 → 加密状态未知
    let encrypted = match sevenz_rust::SevenZReader::open(archive, sevenz_rust::Password::empty()) {
        Ok(_) => Some(false),
        Err(_) => None,
    };
    let reader = sevenz_rust::SevenZReader::open(archive, sevenz_rust::Password::empty())
        .map_err(|e| anyhow!("读取 7z 失败: {e}"))?;
    let entries = reader.archive().files.clone();
    drop(reader);
    let mut tree: Vec<PreviewNode> = Vec::new();
    let mut files = 0usize;
    let mut bytes = 0u64;
    for e in &entries {
        let is_dir = !e.has_stream();
        let size = if is_dir { 0 } else { e.size() };
        if !is_dir {
            files += 1;
            bytes += size;
        }
        tree_insert(&mut tree, e.name(), is_dir, size);
    }
    for n in &mut tree {
        n.aggregate();
    }
    Ok((files, bytes, encrypted, tree))
}

/// RAR 预览：用 7z l -slt 解析目录树（RAR 文件名默认不加密，无密码即可列出）
fn preview_rar(archive: &Path) -> Result<(usize, u64, Option<bool>, Vec<PreviewNode>)> {
    let (items, encrypted) = sevenz_list(archive, None)?;
    let mut tree: Vec<PreviewNode> = Vec::new();
    let mut files = 0usize;
    let mut bytes = 0u64;
    for it in &items {
        let path = it.path.replace('\\', "/");
        if !it.is_dir {
            files += 1;
            bytes += it.size;
        }
        tree_insert(&mut tree, &path, it.is_dir, it.size);
    }
    for n in &mut tree {
        n.aggregate();
    }
    Ok((files, bytes, Some(encrypted), tree))
}

// ---------------------------------------------------------------------------
// 单条目抽取（拖出支持）与 zip 追加（拖入支持）
// ---------------------------------------------------------------------------

/// 运行 7z 并返回二进制 stdout（用于 -so 单条目输出，避免文本转换损坏数据）
fn run_7z_capture_bytes(seven: &Path, args: &[String]) -> Result<(Vec<u8>, bool)> {
    let out = std::process::Command::new(seven)
        .args(args)
        .output()
        .with_context(|| format!("运行 7-Zip 失败: {}", seven.display()))?;
    Ok((out.stdout, out.status.success()))
}

fn map_zip_pw_err(e: zip::result::ZipError) -> anyhow::Error {
    if matches!(e, zip::result::ZipError::InvalidPassword) {
        anyhow!(WRONG_PASSWORD_MSG)
    } else {
        anyhow!("读取 zip 条目失败: {e}")
    }
}

/// tar 系列内单条目抽取
fn extract_tar_entry_bytes(archive: &Path, entry_name: &str, format: Format) -> Result<Vec<u8>> {
    let inner: Box<dyn Read> = match format {
        Format::Tar => Box::new(File::open(archive)?),
        Format::TarGz => Box::new(GzDecoder::new(File::open(archive)?)),
        Format::TarBz2 => Box::new(BzDecoder::new(File::open(archive)?)),
        Format::TarXz => Box::new(XzDecoder::new(File::open(archive)?)),
        Format::TarZst => Box::new(ZstDecoder::new(File::open(archive)?)?),
        _ => unreachable!(),
    };
    let mut ar = TarArchive::new(inner);
    for entry in ar.entries()? {
        let mut entry = entry?;
        let path = entry
            .path()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let path = path.trim_start_matches("./").to_string();
        if path == entry_name {
            if entry.header().entry_type().is_dir() {
                bail!("目录条目无法拖出为文件");
            }
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            return Ok(buf);
        }
    }
    bail!("压缩包内不存在条目: {entry_name}")
}

/// 提取压缩包内单个条目为内存字节（GUI 拖出 / 按需读取用）
///
/// 支持 zip / 7z / rar / tar 系列；单文件流格式（gz / bz2 / xz / zst）整体解压。
pub fn extract_entry_bytes(archive: &Path, entry_name: &str, password: Option<&str>) -> Result<Vec<u8>> {
    // 分卷：合并到临时文件后按普通压缩包处理，结束时删除
    let mut tmp_guard: Option<PathBuf> = None;
    let resolved = if let Some(parts) = resolve_split(archive)? {
        if parts.len() < 2 {
            bail!("分卷不完整：仅找到 {} 段", parts.len());
        }
        let tmp = merge_split(&parts)?;
        tmp_guard = Some(tmp.clone());
        tmp
    } else {
        archive.to_path_buf()
    };
    let result = extract_entry_bytes_inner(&resolved, entry_name, password);
    if let Some(t) = tmp_guard {
        let _ = fs::remove_file(t);
    }
    result
}

fn extract_entry_bytes_inner(archive: &Path, entry_name: &str, password: Option<&str>) -> Result<Vec<u8>> {
    let format = Format::detect(archive)?;
    match format {
        Format::Zip => {
            let mut zip = zip::ZipArchive::new(File::open(archive)?).context("读取 zip 失败")?;
            for i in 0..zip.len() {
                let mut e = match password {
                    Some(pw) => zip
                        .by_index_with_options(
                            i,
                            zip::read::ZipReadOptions::new().password(Some(pw.as_bytes())),
                        )
                        .map_err(map_zip_pw_err)?,
                    None => zip.by_index(i).map_err(map_zip_pw_err)?,
                };
                let name = crate::decode_zip_name(e.name_raw());
                if name != entry_name {
                    continue;
                }
                if e.is_dir() {
                    bail!("目录条目无法拖出为文件");
                }
                let mut buf = Vec::with_capacity(e.size().min(64 << 20) as usize);
                e.read_to_end(&mut buf)
                    .map_err(|err| anyhow!("读取条目失败: {err}"))?;
                return Ok(buf);
            }
            bail!("压缩包内不存在条目: {entry_name}")
        }
        Format::SevenZ => {
            let pw = match password {
                Some(p) => sevenz_rust::Password::from(p),
                None => sevenz_rust::Password::empty(),
            };
            let mut reader = sevenz_rust::SevenZReader::open(archive, pw.clone())
                .map_err(|e| anyhow!("读取 7z 失败: {e}"))?;
            let mut buf: Vec<u8> = Vec::new();
            let mut found = false;
            reader
                .for_each_entries(|entry, r| {
                    if entry.has_stream() && entry.name() == entry_name {
                        found = true;
                        io::copy(r, &mut buf)?;
                        return Ok(false); // 找到即停止后续解压
                    }
                    Ok(true)
                })
                .map_err(|e| {
                    if matches!(&e, sevenz_rust::Error::MaybeBadPassword(_)) {
                        anyhow!(WRONG_PASSWORD_MSG)
                    } else if matches!(&e, sevenz_rust::Error::PasswordRequired) {
                        anyhow!("该压缩包已加密，请输入密码后重试")
                    } else {
                        anyhow!("读取 7z 条目失败: {e}")
                    }
                })?;
            if !found {
                bail!("压缩包内不存在条目: {entry_name}");
            }
            Ok(buf)
        }
        Format::Rar => {
            let seven = find_7z().context(
                "未找到 7-Zip（7z.exe）。RAR 解压需要 7-Zip 引擎：请将 7z.exe 与 7z.dll 放到程序目录，或设置环境变量 SEVEN_ZIP 指向 7z.exe",
            )?;
            let (items, _) = sevenz_list(archive, password)?;
            let target = items
                .iter()
                .find(|it| !it.is_dir && it.path.replace('\\', "/") == entry_name)
                .with_context(|| format!("压缩包内不存在条目: {entry_name}"))?;
            let mut args = vec!["e".to_string(), "-so".to_string(), "-y".to_string()];
            if let Some(pw) = password {
                args.push(format!("-p{pw}"));
            }
            args.push(archive.to_string_lossy().to_string());
            args.push(target.path.clone());
            let (bytes, ok) = run_7z_capture_bytes(&seven, &args)?;
            if !ok {
                if String::from_utf8_lossy(&bytes).contains("Wrong password")
                    || String::from_utf8_lossy(&bytes).contains("password is incorrect")
                {
                    return Err(anyhow!(WRONG_PASSWORD_MSG));
                }
                bail!("7-Zip 提取 RAR 条目失败: {}", String::from_utf8_lossy(&bytes).trim());
            }
            Ok(bytes)
        }
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            extract_tar_entry_bytes(archive, entry_name, format)
        }
        // 单文件流格式：整体解压为字节
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            let mut out = Vec::new();
            match format {
                Format::Gz => GzDecoder::new(File::open(archive)?).read_to_end(&mut out)?,
                Format::Bz2 => BzDecoder::new(File::open(archive)?).read_to_end(&mut out)?,
                Format::Xz => XzDecoder::new(File::open(archive)?).read_to_end(&mut out)?,
                Format::Zst => ZstDecoder::new(File::open(archive)?)?.read_to_end(&mut out)?,
                _ => unreachable!(),
            };
            Ok(out)
        }
    }
}

/// 向现有 zip 压缩包追加文件/文件夹（拖入支持）。
///
/// 仅支持未加密的 zip：重写压缩包，原条目保持压缩方式与时间戳，新文件按压缩默认配置写入。
/// 加密压缩包返回错误（避免静默丢失加密保护）。
pub fn append_files_to_zip(archive: &Path, files: &[PathBuf]) -> Result<()> {
    if Format::detect(archive)? != Format::Zip {
        bail!("仅支持向 zip 压缩包追加文件");
    }
    if files.is_empty() {
        bail!("没有可追加的文件");
    }
    // 加密包不支持追加（重写会丢失加密，且需密码）
    {
        let mut z = zip::ZipArchive::new(File::open(archive)?).context("读取 zip 失败")?;
        for i in 0..z.len() {
            if z.by_index_raw(i)
                .with_context(|| format!("读取 zip 条目 {i} 失败"))?
                .encrypted()
            {
                bail!("加密压缩包暂不支持拖入添加文件");
            }
        }
    }

    let tmp = archive.with_extension("zip.tmp");
    let plain_opts: SimpleFileOptions = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(6))
        .unix_permissions(0o644);
    {
        let file = File::create(&tmp).with_context(|| format!("创建临时文件失败: {}", tmp.display()))?;
        let mut zw = zip::ZipWriter::new(file);
        // 复制原条目（保留路径 / 压缩方式 / 时间戳）
        {
            let mut z = zip::ZipArchive::new(File::open(archive)?).context("读取 zip 失败")?;
            for i in 0..z.len() {
                let mut e = z.by_index(i).map_err(map_zip_pw_err)?;
                let name = crate::decode_zip_name(e.name_raw());
                let opts = SimpleFileOptions::default()
                    .compression_method(e.compression())
                    .unix_permissions(0o644);
                let opts = match e.last_modified() {
                    Some(t) => opts.last_modified_time(t),
                    None => opts,
                };
                if e.is_dir() {
                    zw.add_directory(&name, opts)?;
                } else {
                    zw.start_file(&name, opts)?;
                    io::copy(&mut e, &mut zw).with_context(|| format!("复制条目 {name} 失败"))?;
                }
            }
        }
        // 追加新文件 / 文件夹
        for src in files {
            if !src.exists() {
                bail!("待追加的文件不存在: {}", src.display());
            }
            let base = src.parent().unwrap_or_else(|| Path::new("."));
            for entry in WalkDir::new(src).follow_links(false) {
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
                    zw.start_file(&rel, plain_opts)?;
                    let mut f = File::open(path).with_context(|| format!("打开文件失败: {}", path.display()))?;
                    io::copy(&mut f, &mut zw).with_context(|| format!("写入 {rel} 失败"))?;
                }
            }
        }
        zw.finish().context("写入 zip 失败")?;
    }
    fs::rename(&tmp, archive).with_context(|| format!("替换压缩包失败: {}", archive.display()))?;
    Ok(())
}
