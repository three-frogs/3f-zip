//! 格式定义与识别：扩展名解析（压缩时）与 magic bytes 检测（解压时）

use anyhow::{bail, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// 支持的压缩/归档格式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// zip 归档
    Zip,
    /// 裸 tar 归档
    Tar,
    /// tar + gzip
    TarGz,
    /// tar + bzip2
    TarBz2,
    /// tar + xz
    TarXz,
    /// tar + zstd
    TarZst,
    /// 单文件 gzip
    Gz,
    /// 单文件 bzip2
    Bz2,
    /// 单文件 xz
    Xz,
    /// 单文件 zstd
    Zst,
    /// 7z 归档（仅支持解压）
    SevenZ,
    /// rar 归档（仅支持解压，使用 7-Zip 引擎）
    Rar,
}

impl Format {
    /// 按扩展名解析格式（用于压缩时的输出格式选择）
    pub fn from_extension(path: &Path) -> Option<Format> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            return Some(Format::TarGz);
        }
        if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") || name.ends_with(".tbz") {
            return Some(Format::TarBz2);
        }
        if name.ends_with(".tar.xz") || name.ends_with(".txz") {
            return Some(Format::TarXz);
        }
        if name.ends_with(".tar.zst") || name.ends_with(".tzst") || name.ends_with(".tar.zstd") {
            return Some(Format::TarZst);
        }
        if name.ends_with(".zip") {
            return Some(Format::Zip);
        }
        if name.ends_with(".tar") {
            return Some(Format::Tar);
        }
        if name.ends_with(".gz") || name.ends_with(".gzip") {
            return Some(Format::Gz);
        }
        if name.ends_with(".bz2") {
            return Some(Format::Bz2);
        }
        if name.ends_with(".xz") {
            return Some(Format::Xz);
        }
        if name.ends_with(".zst") || name.ends_with(".zstd") {
            return Some(Format::Zst);
        }
        if name.ends_with(".7z") {
            return Some(Format::SevenZ);
        }
        if name.ends_with(".rar") {
            return Some(Format::Rar);
        }
        None
    }

    /// 按文件头 magic bytes 检测格式（用于解压时的自动识别）
    pub fn detect(path: &Path) -> Result<Format> {
        let mut f = File::open(path)?;
        let mut magic = [0u8; 6];
        let n = f.read(&mut magic)?;
        if n >= 2 && magic[0] == 0x50 && magic[1] == 0x4B {
            // PK\x03\x04 / PK\x05\x06 / PK\x07\x08 → zip
            return Ok(Format::Zip);
        }
        if n >= 2 && magic[0] == 0x1F && magic[1] == 0x8B {
            return Ok(tar_variant(path, Format::Gz, &["tar.gz", "tgz"]));
        }
        if n >= 3 && magic[0] == 0x42 && magic[1] == 0x5A && magic[2] == 0x68 {
            return Ok(tar_variant(path, Format::Bz2, &["tar.bz2", "tbz2", "tbz"]));
        }
        if n >= 6 && magic == [0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00] {
            return Ok(tar_variant(path, Format::Xz, &["tar.xz", "txz"]));
        }
        if n >= 4 && magic[0] == 0x28 && magic[1] == 0xB5 && magic[2] == 0x2F && magic[3] == 0xFD {
            return Ok(tar_variant(path, Format::Zst, &["tar.zst", "tzst", "tar.zstd"]));
        }
        if n >= 6 && magic[0] == 0x37 && magic[1] == 0x7A && magic[2] == 0xBC && magic[3] == 0xAF && magic[4] == 0x27 && magic[5] == 0x1C {
            return Ok(Format::SevenZ);
        }
        // RAR：Rar!\x1A\x07（RAR4）或 Rar!\x1A\x07\x01\x00（RAR5，前 6 字节相同）
        if n >= 6 && &magic[..4] == b"Rar!" && magic[4] == 0x1A && magic[5] == 0x07 {
            return Ok(Format::Rar);
        }
        // 裸 tar：offset 257 处为 "ustar"
        let mut ustar = [0u8; 5];
        f.seek(SeekFrom::Start(257))?;
        if f.read_exact(&mut ustar).is_ok() && &ustar == b"ustar" {
            return Ok(Format::Tar);
        }
        bail!(
            "无法识别的压缩格式（magic bytes: {:02X?}），支持: zip / rar / 7z / tar / tar.gz / tar.bz2 / tar.xz / tar.zst / gz / bz2 / xz / zst",
            &magic[..n]
        );
    }

    /// 格式描述
    pub fn describe(&self) -> &'static str {
        match self {
            Format::Zip => "zip 归档",
            Format::Tar => "tar 归档",
            Format::TarGz => "tar+gzip 归档",
            Format::TarBz2 => "tar+bzip2 归档",
            Format::TarXz => "tar+xz 归档",
            Format::TarZst => "tar+zstd 归档",
            Format::Gz => "gzip 单文件压缩",
            Format::Bz2 => "bzip2 单文件压缩",
            Format::Xz => "xz 单文件压缩",
            Format::Zst => "zstd 单文件压缩",
            Format::SevenZ => "7z 归档（解压）",
            Format::Rar => "rar 归档（解压）",
        }
    }

    /// 是否属于「单文件压缩」格式（非归档容器）
    pub fn is_single_file(&self) -> bool {
        matches!(self, Format::Gz | Format::Bz2 | Format::Xz | Format::Zst)
    }

    /// 是否可作为压缩输出格式（7z / rar 只能解压）
    pub fn is_compressible(&self) -> bool {
        !matches!(self, Format::SevenZ | Format::Rar)
    }
}

/// 去掉常见归档/压缩扩展名（用于生成默认输出目录名 / 单文件解压名）
pub fn strip_archive_ext(name: &str) -> String {
    let lower = name.to_lowercase();
    // 注意顺序：先匹配多段扩展名
    const EXTS: [&str; 20] = [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tar.zstd", ".tzst", ".tbz2", ".tbz",
        ".txz", ".tgz", ".zip", ".7z", ".rar", ".tar", ".gz", ".gzip", ".bz2", ".xz", ".zst",
        ".zstd",
    ];
    for ext in EXTS {
        if lower.ends_with(ext) {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    name.to_string()
}

/// 外层压缩流 + 文件扩展名 → 判断是否为 tar 系归档
fn tar_variant(path: &Path, single: Format, tar_suffixes: &[&str]) -> Format {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if tar_suffixes.iter().any(|s| name.ends_with(s)) {
        match single {
            Format::Gz => Format::TarGz,
            Format::Bz2 => Format::TarBz2,
            Format::Xz => Format::TarXz,
            Format::Zst => Format::TarZst,
            _ => single,
        }
    } else {
        single
    }
}
