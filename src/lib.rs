//! 3F-ZIP 核心库：压缩 / 解压 / 格式识别
//! 供 CLI（zip3f）与 GUI（zip3f-gui）复用

pub mod compress;
pub mod extract;
pub mod format;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 一次压缩 / 解压任务的实时进度（供 GUI 弹窗展示）
#[derive(Debug, Clone)]
pub struct Progress {
    /// 当前阶段（如 "压缩中" / "解压中" / "解压外层流"）
    pub stage: &'static str,
    /// 当前正在处理的文件（相对名/文件名），可能为空
    pub file: String,
    /// 已处理文件数
    pub files_done: usize,
    /// 总文件数；0 表示未知
    pub files_total: usize,
    /// 已处理字节数
    pub bytes_done: u64,
    /// 总字节数；0 表示未知
    pub bytes_total: u64,
}

impl Progress {
    pub fn new(stage: &'static str) -> Self {
        Self {
            stage,
            file: String::new(),
            files_done: 0,
            files_total: 0,
            bytes_done: 0,
            bytes_total: 0,
        }
    }

    /// 进度比例（0.0~1.0）；总量未知时返回 None
    pub fn fraction(&self) -> Option<f32> {
        if self.bytes_total > 0 {
            Some(self.bytes_done as f32 / self.bytes_total as f32)
        } else if self.files_total > 0 {
            Some(self.files_done as f32 / self.files_total as f32)
        } else {
            None
        }
    }
}

/// 取消标志查询：true 表示用户请求取消
pub fn cancelled(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

/// 压缩级别（更快 / 均衡 / 更小）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// 速度优先，压缩率低
    Fast,
    /// 均衡（默认）
    Balanced,
    /// 体积优先，压缩率高
    Small,
}

impl Default for Level {
    fn default() -> Self {
        Level::Balanced
    }
}

impl Level {
    /// 人类可读名称
    pub fn name(&self) -> &'static str {
        match self {
            Level::Fast => "更快",
            Level::Balanced => "均衡",
            Level::Small => "更小",
        }
    }

    /// 映射为各压缩器的数值级别
    pub fn level(&self) -> u32 {
        match self {
            Level::Fast => 1,
            Level::Balanced => 6,
            Level::Small => 9,
        }
    }
}

/// 归档内容预览节点（解压前展示目录树）
#[derive(Debug, Clone)]
pub struct PreviewNode {
    /// 节点名（不含路径）
    pub name: String,
    pub is_dir: bool,
    /// 解压后大小（目录为子项聚合大小）
    pub size: u64,
    /// 目录下文件数（含子目录内文件）
    pub files: usize,
    pub children: Vec<PreviewNode>,
}

impl PreviewNode {
    pub fn dir(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            is_dir: true,
            size: 0,
            files: 0,
            children: Vec::new(),
        }
    }

    pub fn file(name: impl Into<String>, size: u64) -> Self {
        Self {
            name: name.into(),
            is_dir: false,
            size,
            files: 0,
            children: Vec::new(),
        }
    }

    /// 聚合目录的大小与文件数（文件节点保持自身 size）
    pub fn aggregate(&mut self) {
        if !self.is_dir {
            return;
        }
        let mut size = 0u64;
        let mut files = 0usize;
        for c in &mut self.children {
            c.aggregate();
            size += c.size;
            if c.is_dir {
                files += c.files;
            } else {
                files += 1;
            }
        }
        self.size = size;
        self.files = files;
    }
}

/// 一次压缩 / 解压任务的摘要结果
#[derive(Debug, Clone)]
pub struct TaskSummary {
    /// "压缩" 或 "解压"
    pub action: &'static str,
    /// 格式描述
    pub format: String,
    /// 输入路径
    pub input: PathBuf,
    /// 输出路径
    pub output: PathBuf,
    /// 处理的文件数（不含目录）
    pub files: usize,
    /// 输入字节数
    pub bytes_in: u64,
    /// 输出字节数
    pub bytes_out: u64,
    /// 耗时
    pub duration: Duration,
}

impl TaskSummary {
    /// 人类可读的一行摘要
    pub fn to_line(&self) -> String {
        format!(
            "{}完成: {} → {}\n格式: {} | 文件: {} | 输入: {} | 输出: {} | 耗时: {:.2}s",
            self.action,
            self.input.display(),
            self.output.display(),
            self.format,
            self.files,
            human_size(self.bytes_in),
            human_size(self.bytes_out),
            self.duration.as_secs_f64(),
        )
    }

    /// 简短结果（GUI 结果区用）
    pub fn to_short(&self) -> String {
        format!(
            "{}完成: 共 {} 个文件 | 输入 {} | 输出 {} | 耗时 {:.2}s\n输出位置: {}",
            self.action,
            self.files,
            human_size(self.bytes_in),
            human_size(self.bytes_out),
            self.duration.as_secs_f64(),
            self.output.display(),
        )
    }
}

/// zip 条目名解码：优先 UTF-8；非 UTF-8 字节按 GBK/GB18030 解码（
/// Windows 传统工具创建的 zip 常以 GBK 存储中文文件名，zip crate 默认按
/// cp437 解码会显示为乱码）
pub fn decode_zip_name(raw: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }
    let (cow, _, _) = encoding_rs::GB18030.decode(raw);
    cow.into_owned()
}

/// 字节数 → 人类可读
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.2} {}", UNITS[i])
    }
}
