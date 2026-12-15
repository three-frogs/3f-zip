//! 3F-ZIP 图形界面（egui）
//!
//! 参照「轻压 Lightzip」交互方案 V1.0：
//! - 统一拖拽入口：拖入压缩包即解压、拖入文件/文件夹即压缩（自动识别意图）
//! - 压缩设置渐进展开：多项目清单 + 格式 + 压缩级别（更快/均衡/更小）+ 可选密码
//! - 压缩进行中状态可见：大百分比 + 速度 + 已完成/总量 + 当前文件 + 取消任务
//! - 解压内容预览：包信息 + 目录树 + 解压位置（新建同名文件夹 / 解压到当前文件夹）
//! - 完成态：绿色对勾 + 压缩完成
//!
//! 支持两种启动方式：
//! - 直接运行：手动拖放 / 选择进行压缩或解压
//! - `zip3f-gui compress <path> [-o <out>]` / `zip3f-gui extract <path> [-o <out>]`：自动执行任务（供右键菜单调用）

#![cfg_attr(windows, windows_subsystem = "windows")]

use eframe::egui;
use egui::{Color32, RichText, Stroke, Vec2};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;
use virtual_file_transfer::{begin_drag, FactorySource, SourceReader, VirtualFile};

/// OLE 拖放进行中标志：防止 DoDragDrop 模态循环派发的重绘导致 eframe 重入
static DRAGGING: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// 主题常量（品牌蓝）
// ---------------------------------------------------------------------------

const BRAND_BLUE: Color32 = Color32::from_rgb(0x1E, 0x7C, 0xF0);
const BRAND_BLUE_DARK: Color32 = Color32::from_rgb(0x16, 0x5F, 0xC4);
const LIGHT_BG: Color32 = Color32::from_rgb(0xF5, 0xF7, 0xFA);
const CARD_BG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
const STATUS_BG: Color32 = Color32::from_rgb(0xF0, 0xF2, 0xF5);
const TEXT_MAIN: Color32 = Color32::from_rgb(0x33, 0x3A, 0x45);
const TEXT_WEAK: Color32 = Color32::from_rgb(0x8A, 0x93, 0xA1);
const DROP_FILL: Color32 = Color32::from_rgb(0xEE, 0xF5, 0xFF);
const SUCCESS_GREEN: Color32 = Color32::from_rgb(0x2E, 0xB8, 0x6B);
const DANGER_RED: Color32 = Color32::from_rgb(0xE0, 0x46, 0x46);

/// 归档格式（多项目可压缩）
const ARCHIVE_FMTS: [&str; 6] = ["zip", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"];
/// 单文件压缩格式（仅单文件可压缩）
const SINGLE_FMTS: [&str; 4] = ["gz", "bz2", "xz", "zst"];

// ---------------------------------------------------------------------------
// 视图与数据
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    /// 空状态：统一拖拽入口
    Home,
    /// 新建压缩（多项目清单 + 设置）
    Compress,
    /// 解压内容预览
    Extract,
    /// 完成态
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DestMode {
    /// 压缩包同目录下新建同名文件夹
    SameName,
    /// 直接解压到压缩包所在文件夹
    Current,
    /// 解压到用户指定的目录
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickTarget {
    AddFiles,
    AddFolder,
    OutPath,
    ExtractPath,
}

/// 一个待压缩项目（文件或文件夹）
struct ProjectItem {
    path: PathBuf,
    name: String,
    is_dir: bool,
    size: u64,
    files: usize,
}

/// 后台 → UI 的统一消息
enum Msg {
    TaskProgress(zip3f::Progress),
    TaskDone(Result<zip3f::TaskSummary, String>),
    Pick(PickTarget, Option<PathBuf>),
    Projects(Vec<ProjectItem>),
    Preview(Result<Arc<zip3f::extract::ArchiveInfo>, String>),
    /// 拖入追加完成（Ok 为追加项目数）
    Appended(Result<usize, String>),
    /// 拖出条目字节已准备好（Ok 为 显示路径, 大小, 内容），随后在独立线程执行 OLE 拖放
    DragOutReady(Result<Vec<(String, u64, Arc<Vec<u8>>)>, String>),
}

/// 拖出请求：一组文件（压缩包内条目路径, 拖出显示路径, 大小）
struct DragOutReq {
    files: Vec<(String, String, u64)>,
}

/// 命令行自动任务（右键菜单调用）
#[derive(Clone)]
struct AutoTask {
    action: String,
    path: String,
    out: Option<String>,
}

/// 解压视图状态
struct ExtractState {
    path: PathBuf,
    /// 预览加载结果（加载完成后为 Some）
    info: Option<Result<Arc<zip3f::extract::ArchiveInfo>, String>>,
    dest_mode: DestMode,
    /// 自定义解压目录（仅 dest_mode == Custom 时使用）
    custom_dest: String,
    /// 解压密码（加密 zip / 7z / rar 使用）
    password: String,
    /// 解压错误提示（如密码错误，供重新输入后重试）
    err: Option<String>,
    /// 普通提示（如拖入追加结果）
    notice: Option<String>,
    /// 目录树中当前选中的条目（压缩包内路径），用于行高亮
    selected: Option<String>,
}

struct DoneState {
    ok: bool,
    title: String,
    msg: String,
    output: PathBuf,
}

impl Clone for DoneState {
    fn clone(&self) -> Self {
        Self {
            ok: self.ok,
            title: self.title.clone(),
            msg: self.msg.clone(),
            output: self.output.clone(),
        }
    }
}

struct GuiApp {
    view: View,
    // 压缩
    projects: Vec<ProjectItem>,
    out: String,
    fmt: String,
    level: zip3f::Level,
    password: String,
    /// 分卷大小（字节）；None = 不分卷
    split_size: Option<u64>,
    /// 分卷大小输入文本（自定义模式）
    split_input: String,
    /// 分卷模式选择：none/100MB/500MB/1GB/2GB/custom
    split_mode: String,
    // 解压
    extract: Option<ExtractState>,
    // 任务
    task_kind: Option<&'static str>,
    busy: bool,
    status: String,
    progress: Option<zip3f::Progress>,
    speed: Option<f32>,
    speed_state: Option<(Instant, u64)>,
    cancel: Option<Arc<AtomicBool>>,
    done: Option<DoneState>,
    // 消息
    tx: Option<Sender<Msg>>,
    rx: Option<Receiver<Msg>>,
    pick_target: Option<PickTarget>,
    /// 等待项目统计完成后自动开始压缩（右键菜单场景）
    pending_auto_compress: bool,
}

impl GuiApp {
    fn new(cc: &eframe::CreationContext<'_>, auto: Option<AutoTask>) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        let mut app = GuiApp {
            view: View::Home,
            projects: Vec::new(),
            out: String::new(),
            fmt: "zip".to_string(),
            level: zip3f::Level::Balanced,
            password: String::new(),
            split_size: None,
            split_input: String::new(),
            split_mode: "none".to_string(),
            extract: None,
            task_kind: None,
            busy: false,
            status: "就绪。把文件、文件夹或压缩包拖进来即可。".to_string(),
            progress: None,
            speed: None,
            speed_state: None,
            cancel: None,
            done: None,
            tx: None,
            rx: None,
            pick_target: None,
            pending_auto_compress: false,
        };
        if let Some(task) = auto {
            match task.action.as_str() {
                "compress" => {
                    app.status = "正在执行右键任务：压缩…".to_string();
                    app.add_projects(vec![PathBuf::from(&task.path)], true);
                    if let Some(o) = task.out {
                        app.out = o;
                    }
                }
                "extract" => {
                    app.status = "正在执行右键任务：解压…".to_string();
                    let p = PathBuf::from(&task.path);
                    if let Some(o) = task.out {
                        app.extract = Some(ExtractState {
                            path: p,
                            info: None,
                            dest_mode: DestMode::SameName,
                            custom_dest: String::new(),
                            password: String::new(),
                            err: None,
                            notice: None,
                            selected: None,
                        });
                        app.start_extract_with_output(PathBuf::from(o));
                    } else {
                        app.goto_extract(p);
                        app.spawn_extract();
                    }
                }
                // 打开压缩包进入浏览界面（不自动解压；供「打开方式」调用）
                "open" => {
                    app.status = "正在读取压缩包内容…".to_string();
                    app.goto_extract(PathBuf::from(&task.path));
                }
                _ => {}
            }
        }
        app
    }

    // -----------------------------------------------------------------------
    // 流程入口
    // -----------------------------------------------------------------------

    /// 意图识别：单个压缩包 → 解压；否则 → 追加为压缩项目
    fn route_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if paths.len() == 1 && is_archive_path(&paths[0]) {
            self.goto_extract(paths[0].clone());
        } else {
            self.add_projects(paths, false);
        }
    }

    /// 进入解压视图并后台加载预览
    fn goto_extract(&mut self, path: PathBuf) {
        self.view = View::Extract;
        self.extract = Some(ExtractState {
            path: path.clone(),
            info: None,
            dest_mode: DestMode::SameName,
            custom_dest: String::new(),
            password: String::new(),
            err: None,
            notice: None,
            selected: None,
        });
        self.status = "正在读取压缩包内容…".to_string();
        let tx = self.make_tx();
        std::thread::spawn(move || {
            let r = zip3f::extract::preview(&path).map(Arc::new);
            let _ = tx.send(Msg::Preview(r.map_err(|e| e.to_string())));
        });
    }

    /// 追加压缩项目（后台统计大小与文件数）
    fn add_projects(&mut self, paths: Vec<PathBuf>, auto_start: bool) {
        self.view = View::Compress;
        self.pending_auto_compress = auto_start;
        let tx = self.make_tx();
        std::thread::spawn(move || {
            let items = paths
                .into_iter()
                .map(|p| {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    let (is_dir, size, files) = if p.is_dir() {
                        let mut files = 0usize;
                        let mut size = 0u64;
                        for e in walkdir::WalkDir::new(&p).follow_links(false) {
                            if let Ok(e) = e {
                                if e.file_type().is_file() {
                                    files += 1;
                                    size += e.metadata().map(|m| m.len()).unwrap_or(0);
                                }
                            }
                        }
                        (true, size, files)
                    } else {
                        (false, std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0), 1)
                    };
                    ProjectItem {
                        path: p,
                        name,
                        is_dir,
                        size,
                        files,
                    }
                })
                .collect();
            let _ = tx.send(Msg::Projects(items));
        });
    }

    /// 获取共享消息发送端（首次创建 channel，此后复用同一 channel）
    fn make_tx(&mut self) -> Sender<Msg> {
        if self.tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            self.tx = Some(tx.clone());
            self.rx = Some(rx);
            tx
        } else {
            self.tx.as_ref().expect("tx 已初始化").clone()
        }
    }

    /// 压缩默认输出路径：单项目 <名>.zip；多项目 <首个>等N项.zip
    fn default_archive_path(&self) -> PathBuf {
        // 统计尚未完成时 projects 可能为空（首帧渲染），给出占位路径避免越界
        let Some(first) = self.projects.first() else {
            return PathBuf::from("新建压缩.zip");
        };
        let dir = first.path.parent().unwrap_or_else(|| Path::new("."));
        let base = if self.projects.len() == 1 {
            first.name.clone()
        } else {
            format!("{}等{}项", first.name, self.projects.len())
        };
        let ext = match self.fmt.as_str() {
            "tar.gz" => ".tar.gz",
            "tar.bz2" => ".tar.bz2",
            "tar.xz" => ".tar.xz",
            "tar.zst" => ".tar.zst",
            "tar" => ".tar",
            "gz" => ".gz",
            "bz2" => ".bz2",
            "xz" => ".xz",
            "zst" => ".zst",
            _ => ".zip",
        };
        dir.join(format!("{base}{ext}"))
    }

    /// 解压目标目录：同名文件夹 / 当前文件夹 / 自定义目录
    fn extract_output(&self) -> PathBuf {
        let state = self.extract.as_ref().unwrap();
        let parent = state.path.parent().unwrap_or_else(|| Path::new("."));
        // 分卷（xxx.zip.001）：先去掉 .NNN 段号，再按压缩扩展名去后缀
        let stripped_name = |name: &str| {
            let s = zip3f::extract::strip_split_ext(name);
            zip3f::format::strip_archive_ext(&s)
        };
        match state.dest_mode {
            DestMode::SameName => {
                let name = state
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "extracted".to_string());
                let stripped = stripped_name(&name);
                parent.join(if stripped.is_empty() { "extracted" } else { &stripped })
            }
            DestMode::Current => parent.to_path_buf(),
            DestMode::Custom => {
                let s = state.custom_dest.trim();
                if s.is_empty() {
                    // 未选择时回退到同名文件夹
                    let name = state
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "extracted".to_string());
                    let stripped = stripped_name(&name);
                    parent.join(if stripped.is_empty() { "extracted" } else { &stripped })
                } else {
                    PathBuf::from(s)
                }
            }
        }
    }

    fn start_extract_with_output(&mut self, out: PathBuf) {
        let arc = self.extract.as_ref().unwrap().path.clone();
        let tx = self.make_tx();
        let cancel = Arc::new(AtomicBool::new(false));
        self.task_kind = Some("解压");
        self.cancel = Some(cancel.clone());
        self.progress = Some(zip3f::Progress::new("准备中"));
        self.speed = None;
        self.speed_state = None;
        self.busy = true;
        self.done = None;
        std::thread::spawn(move || {
            let mut cb = |p: &zip3f::Progress| {
                let _ = tx.send(Msg::TaskProgress(p.clone()));
            };
            let r = zip3f::extract::run_with_progress(&arc, Some(&out), &cancel, &mut cb);
            let _ = tx.send(Msg::TaskDone(r.map_err(|e| e.to_string())));
        });
    }

    fn spawn_extract(&mut self) {
        let out = self.extract_output();
        if let Some(st) = &mut self.extract {
            st.err = None;
        }
        let pw = self.extract.as_ref().map(|s| s.password.clone()).unwrap_or_default();
        let arc = self.extract.as_ref().unwrap().path.clone();
        let tx = self.make_tx();
        let cancel = Arc::new(AtomicBool::new(false));
        self.task_kind = Some("解压");
        self.cancel = Some(cancel.clone());
        self.progress = Some(zip3f::Progress::new("准备中"));
        self.speed = None;
        self.speed_state = None;
        self.busy = true;
        self.done = None;
        self.status = "正在解压…".to_string();
        std::thread::spawn(move || {
            let pw_p = if pw.is_empty() { None } else { Some(pw.as_str()) };
            let mut cb = |p: &zip3f::Progress| {
                let _ = tx.send(Msg::TaskProgress(p.clone()));
            };
            let r = zip3f::extract::run_with_progress_pw(&arc, Some(&out), pw_p, &cancel, &mut cb);
            let _ = tx.send(Msg::TaskDone(r.map_err(|e| e.to_string())));
        });
    }

    fn spawn_compress(&mut self) {
        if self.projects.is_empty() {
            self.status = "请先添加要压缩的文件或文件夹".to_string();
            return;
        }
        // 单文件格式仅允许单个文件
        if SINGLE_FMTS.contains(&self.fmt.as_str()) && self.projects.len() > 1 {
            self.status = format!(
                "格式 {} 只能压缩单个文件，请改用 zip / tar / tar.gz 等归档格式",
                self.fmt
            );
            return;
        }
        if SINGLE_FMTS.contains(&self.fmt.as_str()) && self.projects[0].is_dir {
            self.status = format!(
                "格式 {} 只能压缩单个文件，请改用 zip / tar / tar.gz 等归档格式",
                self.fmt
            );
            return;
        }
        if !self.password.is_empty() && self.fmt != "zip" {
            self.status = "设置密码仅支持 ZIP 格式".to_string();
            return;
        }

        let paths: Vec<PathBuf> = self.projects.iter().map(|p| p.path.clone()).collect();
        let out = if self.out.trim().is_empty() {
            self.default_archive_path().to_string_lossy().to_string()
        } else {
            self.out.trim().to_string()
        };
        let fmt = self.fmt.clone();
        let level = self.level;
        let password = self.password.clone();
        // 分卷大小：按 UI 选择计算（none/custom 解析；无效输入视为不分卷并提示）
        let split_size = match self.split_mode.as_str() {
            "100MB" => Some(100 * 1024 * 1024),
            "500MB" => Some(500 * 1024 * 1024),
            "1GB" => Some(1024 * 1024 * 1024),
            "2GB" => Some(2 * 1024 * 1024 * 1024),
            "custom" => parse_split_input(&self.split_input),
            _ => None,
        };
        self.split_size = split_size;
        if self.split_mode == "custom" && !self.split_input.trim().is_empty() && split_size.is_none() {
            self.status = "分卷大小格式无效（示例: 100M / 2G / 104857600）".to_string();
            return;
        }
        let tx = self.make_tx();
        let cancel = Arc::new(AtomicBool::new(false));
        self.task_kind = Some("压缩");
        self.cancel = Some(cancel.clone());
        self.progress = Some(zip3f::Progress::new("准备中"));
        self.speed = None;
        self.speed_state = None;
        self.busy = true;
        self.done = None;
        self.status = "正在压缩…".to_string();
        std::thread::spawn(move || {
            let fmt_p = if fmt.is_empty() { None } else { Some(fmt.as_str()) };
            let pw = if password.is_empty() { None } else { Some(password.as_str()) };
            let mut cb = |p: &zip3f::Progress| {
                let _ = tx.send(Msg::TaskProgress(p.clone()));
            };
            let r = zip3f::compress::run_multi(
                &paths,
                Some(Path::new(&out)),
                fmt_p,
                level,
                pw,
                split_size,
                &cancel,
                &mut cb,
            );
            let _ = tx.send(Msg::TaskDone(r.map_err(|e| e.to_string())));
        });
    }

    // -----------------------------------------------------------------------
    // 消息处理
    // -----------------------------------------------------------------------

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.rx.take() {
            let mut got_done = false;
            loop {
                match rx.try_recv() {
                    Ok(Msg::TaskProgress(p)) => {
                        // 计算速度
                        if let Some((t0, b0)) = self.speed_state {
                            let dt = t0.elapsed().as_secs_f32();
                            if dt >= 0.25 && p.bytes_done >= b0 {
                                self.speed = Some((p.bytes_done - b0) as f32 / dt / (1024.0 * 1024.0));
                                self.speed_state = Some((Instant::now(), p.bytes_done));
                            }
                        } else {
                            self.speed_state = Some((Instant::now(), p.bytes_done));
                        }
                        self.progress = Some(p);
                    }
                    Ok(Msg::TaskDone(Ok(summary))) => {
                        got_done = true;
                        self.busy = false;
                        self.cancel = None;
                        self.progress = None;
                        self.speed = None;
                        self.speed_state = None;
                        let out = summary.output.clone();
                        let msg = format!(
                            "{} · {} 个文件 · 输出 {}",
                            summary.format,
                            summary.files,
                            zip3f::human_size(summary.bytes_out)
                        );
                        let title = format!("{}完成", summary.action);
                        self.done = Some(DoneState {
                            ok: true,
                            title,
                            msg,
                            output: out,
                        });
                        self.view = View::Done;
                        self.status = "任务完成".to_string();
                        ctx.request_repaint();
                        break;
                    }
                    Ok(Msg::TaskDone(Err(e))) => {
                        got_done = true;
                        self.busy = false;
                        self.cancel = None;
                        self.progress = None;
                        self.speed = None;
                        self.speed_state = None;
                        // 解压密码错误：回到解压页提示，保留已输入密码，支持重新输入后重试
                        if self.task_kind == Some("解压") && e.contains("密码错误") {
                            if let Some(st) = &mut self.extract {
                                st.err = Some(e.clone());
                            }
                            self.view = View::Extract;
                            self.status = "密码错误，请重新输入后重试".to_string();
                            ctx.request_repaint();
                            break;
                        }
                        let out = self
                            .extract
                            .as_ref()
                            .map(|s| s.path.clone())
                            .unwrap_or_else(|| PathBuf::new());
                        self.done = Some(DoneState {
                            ok: false,
                            title: "任务失败".to_string(),
                            msg: e,
                            output: out,
                        });
                        self.view = View::Done;
                        self.status = "任务失败".to_string();
                        ctx.request_repaint();
                        break;
                    }
                    Ok(Msg::Pick(target, path)) => {
                        self.pick_target = None;
                        if let Some(p) = path {
                            match target {
                                PickTarget::AddFiles => {
                                    self.route_paths(vec![p]);
                                }
                                PickTarget::AddFolder => {
                                    self.route_paths(vec![p]);
                                }
                                PickTarget::OutPath => self.out = p.to_string_lossy().to_string(),
                                PickTarget::ExtractPath => {
                                    if let Some(st) = &mut self.extract {
                                        st.custom_dest = p.to_string_lossy().to_string();
                                    }
                                }
                            }
                        }
                    }
                    Ok(Msg::Projects(items)) => {
                        let auto = self.pending_auto_compress;
                        self.projects.extend(items);
                        // 手动追加项目时重置输出路径；右键自动任务保留命令行 -o 指定的路径
                        if !auto {
                            self.out.clear();
                        }
                        self.status = format!("已添加 {} 个项目，可继续拖入追加或开始压缩", self.projects.len());
                        if self.pending_auto_compress {
                            self.pending_auto_compress = false;
                            self.spawn_compress();
                        }
                        ctx.request_repaint();
                    }
                    Ok(Msg::Preview(r)) => {
                        if let Some(st) = &mut self.extract {
                            st.info = Some(r.clone());
                        }
                        self.status = match r {
                            Ok(_) => "压缩包内容已加载".to_string(),                            Err(e) => format!("读取压缩包失败: {e}"),
                        };
                        ctx.request_repaint();
                    }
                    Ok(Msg::Appended(r)) => {
                        match r {
                            Ok(n) => {
                                if let Some(st) = &mut self.extract {
                                    st.notice = Some(format!("已追加 {n} 个项目，正在刷新内容…"));
                                    st.info = None; // 重新加载预览
                                }
                                self.status = format!("已追加 {n} 个项目");
                                // 后台重新预览
                                let path = self
                                    .extract
                                    .as_ref()
                                    .map(|s| s.path.clone())
                                    .unwrap_or_default();
                                if !path.as_os_str().is_empty() {
                                    let tx = self.make_tx();
                                    std::thread::spawn(move || {
                                        let r = zip3f::extract::preview(&path).map(Arc::new);
                                        let _ = tx.send(Msg::Preview(r.map_err(|e| e.to_string())));
                                    });
                                }
                            }
                            Err(e) => {
                                if let Some(st) = &mut self.extract {
                                    st.notice = Some(e);
                                }
                                self.status = "追加失败".to_string();
                            }
                        }
                        ctx.request_repaint();
                    }
                    Ok(Msg::DragOutReady(r)) => {
                        match r {
                            Ok(payloads) => {
                                self.status = "拖出已就绪，拖到目标位置松开即可解压".to_string();
                                Self::run_drag_thread(payloads);
                            }
                            Err(e) => {
                                if let Some(st) = &mut self.extract {
                                    st.notice = Some(e);
                                }
                                self.status = "拖出失败".to_string();
                            }
                        }
                        ctx.request_repaint();
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.busy = false;
                        self.cancel = None;
                        self.progress = None;
                        self.status = "任务异常中断".to_string();
                        break;
                    }
                }
            }
            self.rx = Some(rx);
            if !got_done && self.busy {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    /// 文件选择（rfd 原生对话框）
    fn pick(&mut self, target: PickTarget) {
        if self.busy {
            return;
        }
        let tx = self.make_tx();
        self.pick_target = Some(target);
        std::thread::spawn(move || {
            let r: Option<Vec<PathBuf>> = match target {
                PickTarget::AddFiles => rfd::FileDialog::new()
                    .set_title("选择要压缩的文件（可多选）")
                    .pick_files(),
                PickTarget::AddFolder => rfd::FileDialog::new()
                    .set_title("选择要压缩的文件夹")
                    .pick_folder()
                    .map(|p| vec![p]),
                PickTarget::OutPath => rfd::FileDialog::new()
                    .set_title("选择压缩包保存位置")
                    .set_file_name("archive.zip")
                    .save_file()
                    .map(|p| vec![p]),
                PickTarget::ExtractPath => rfd::FileDialog::new()
                    .set_title("选择解压到的文件夹")
                    .pick_folder()
                    .map(|p| vec![p]),
            };
            // 多文件：逐个发送
            match r {
                Some(files) if !files.is_empty() => {
                    for f in files {
                        let _ = tx.send(Msg::Pick(target, Some(f)));
                    }
                }
                _ => {
                    let _ = tx.send(Msg::Pick(target, None));
                }
            }
        });
    }

    // -----------------------------------------------------------------------
    // 拖放处理
    // -----------------------------------------------------------------------

    fn handle_dropped(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let paths: Vec<PathBuf> = dropped
            .into_iter()
            .filter_map(|f| {
                let p = f.path();
                if p.as_os_str().is_empty() {
                    None
                } else {
                    Some(p.to_path_buf())
                }
            })
            .collect();
        if paths.is_empty() {
            return;
        }
        match self.view {
            // 主页：自动识别意图
            View::Home => self.route_paths(paths),
            // 压缩页：追加项目
            View::Compress => self.add_projects(paths, false),
            // 解压页：拖入压缩包切换内容；拖入普通文件/文件夹 → 追加到 zip
            View::Extract => {
                if self.extract.is_none() {
                    return;
                }
                let (archives, plain): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|p| is_archive_path(p));
                if let Some(p) = archives.into_iter().next() {
                    self.goto_extract(p);
                } else if !plain.is_empty() {
                    self.append_dropped(plain);
                }
            }
            View::Done => self.route_paths(paths),
        }
    }

    /// 拖入普通文件/文件夹 → 追加进当前打开的 zip（仅未加密 zip）
    fn append_dropped(&mut self, files: Vec<PathBuf>) {
        let Some(st) = &self.extract else { return };
        let info = st.info.clone();
        let archive = st.path.clone();
        let can_append = match &info {
            Some(Ok(i)) => i.format == zip3f::format::Format::Zip && i.encrypted != Some(true),
            _ => false,
        };
        if !can_append {
            if let Some(st) = &mut self.extract {
                st.notice = Some("仅支持向未加密的 zip 压缩包追加文件（当前格式或加密状态不支持）".to_string());
            }
            return;
        }
        self.status = format!("正在向压缩包追加 {} 个项目…", files.len());
        let tx = self.make_tx();
        std::thread::spawn(move || {
            let r = zip3f::extract::append_files_to_zip(&archive, &files).map(|_| files.len());
            let _ = tx.send(Msg::Appended(r.map_err(|e| e.to_string())));
        });
    }

    /// 拖出：将压缩包内条目作为虚拟文件拖到资源管理器（落点即解压位置）
    ///
    /// 分两步避免阻塞 / 冲突：
    /// 1. 后台线程提取条目字节（不卡 UI）；
    /// 2. 收到字节后，在独立线程执行 OLE 拖放（DoDragDrop 模态循环不与 winit 事件循环嵌套）。
    fn start_drag_out(&mut self, req: DragOutReq) {
        let _ = std::fs::write(
            r"D:\dev\software\7zip\dnd.log",
            format!("drag-out started: {} files\n", req.files.len()),
        );
        let Some(st) = &self.extract else { return };
        let archive = st.path.clone();
        let pw = st.password.clone();
        let pw = if pw.is_empty() { None } else { Some(pw) };
        self.status = format!("正在准备拖出 {} 个项目…", req.files.len());
        let tx = self.make_tx();
        std::thread::spawn(move || {
            let mut payloads: Vec<(String, u64, Arc<Vec<u8>>)> = Vec::new();
            let mut failed: Option<String> = None;
            for (entry_path, display, size) in req.files {
                match zip3f::extract::extract_entry_bytes(&archive, &entry_path, pw.as_deref()) {
                    Ok(bytes) => payloads.push((display, size, Arc::new(bytes))),
                    Err(e) => {
                        failed = Some(format!("读取条目 {entry_path} 失败: {e}"));
                        break;
                    }
                }
            }
            match failed {
                Some(e) => {
                    let _ = tx.send(Msg::DragOutReady(Err(e)));
                }
                None => {
                    let _ = tx.send(Msg::DragOutReady(Ok(payloads)));
                }
            }
        });
    }

    /// 执行 OLE 拖放。必须由拥有窗口的线程（egui/winit 主线程）调用：
    /// DoDragDrop 的模态消息循环需要该线程的消息泵与窗口鼠标捕获才能感知拖拽。
    /// 条目字节已预先提取到内存，FactorySource 只返回内存数据，不涉及压缩包异步读取。
    fn run_drag_thread(payloads: Vec<(String, u64, Arc<Vec<u8>>)>) {
        DRAGGING.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut files: Vec<VirtualFile> = Vec::new();
        for (display, size, bytes) in payloads {
            let data = bytes;
            let source = FactorySource::new(move || {
                Ok(SourceReader::seekable(Cursor::new(data.as_ref().clone())))
            });
            match VirtualFile::new(&display, Box::new(source)) {
                Ok(vf) => files.push(vf.with_size(size)),
                Err(_) => continue, // 非法名称跳过
            }
        }
        if files.is_empty() {
            DRAGGING.store(false, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        // 主线程模态阻塞直到拖放结束（OLE 自行接管鼠标与消息循环）
        let r = begin_drag(files);
        DRAGGING.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = std::fs::write(
            r"D:\dev\software\7zip\dnd.log",
            match r {
                Ok(_) => "drag-out OK\n".to_string(),
                Err(e) => format!("drag-out FAIL: {e}\n"),
            },
        );
    }

    // -----------------------------------------------------------------------
    // 渲染
    // -----------------------------------------------------------------------

    /// 主内容区
    fn ui_content(&mut self, ui: &mut egui::Ui) {
        if self.busy {
            self.ui_progress(ui);
            return;
        }
        match self.view {
            View::Home => self.ui_home(ui),
            View::Compress => self.ui_compress(ui),
            View::Extract => self.ui_extract(ui),
            View::Done => self.ui_done(ui),
        }
    }

    /// 空状态主页：统一拖拽入口
    fn ui_home(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        egui::Frame::new()
            .fill(DROP_FILL)
            .stroke(Stroke::new(1.0, Color32::from_rgb(0xBB, 0xD7, 0xFA)))
            .corner_radius(16)
            .inner_margin(egui::Margin::same(28))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(26.0);
                    ui.label(RichText::new("📁").size(64.0));
                    ui.add_space(12.0);
                    ui.label(RichText::new("把文件拖进来").size(26.0).strong().color(TEXT_MAIN));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("自动识别压缩包或普通文件 - 压缩与解压都不用先选模式")
                            .size(13.0)
                            .color(TEXT_WEAK),
                    );
                    ui.add_space(10.0);
                    ui.label(RichText::new("拖入文件、文件夹或压缩包").size(15.0).color(TEXT_MAIN));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("ZIP · 7Z · TAR · TAR.GZ · 支持 10+ 格式")
                            .size(12.0)
                            .color(TEXT_WEAK),
                    );
                    ui.add_space(22.0);
                    ui.horizontal(|ui| {
                        ui.add_space((ui.available_width() - 220.0) / 2.0 - 4.0);
                        if self.primary_button(ui, "选择文件").clicked() {
                            self.pick(PickTarget::AddFiles);
                        }
                        if self.primary_button(ui, "选择文件夹").clicked() {
                            self.pick(PickTarget::AddFolder);
                        }
                    });
                    ui.add_space(26.0);
                });
            });
        ui.add_space(14.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("拖入压缩包直接解压 · 拖入文件/文件夹自动进入压缩设置")
                    .size(12.0)
                    .color(TEXT_WEAK),
            );
        });
    }

    /// 压缩设置：项目清单 + 设置（渐进展开）
    fn ui_compress(&mut self, ui: &mut egui::Ui) {
        // 标题行
        ui.horizontal(|ui| {
            ui.label(RichText::new("新建压缩").size(20.0).strong().color(TEXT_MAIN));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("清空").color(BRAND_BLUE_DARK))
                            .fill(Color32::from_rgb(0xEC, 0xF3, 0xFF))
                            .stroke(Stroke::new(1.0, Color32::from_rgb(0xC7, 0xDD, 0xFA)))
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    self.projects.clear();
                    self.out.clear();
                    self.status = "已清空项目".to_string();
                }
            });
        });
        let total_size: u64 = self.projects.iter().map(|p| p.size).sum();
        ui.label(
            RichText::new(format!(
                "{} 个项目 · {} · 拖入更多文件可直接追加",
                self.projects.len(),
                zip3f::human_size(total_size)
            ))
            .size(13.0)
            .color(TEXT_WEAK),
        );
        ui.add_space(10.0);

        // 上：项目清单（全宽）
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(Stroke::new(1.0, Color32::from_rgb(0xE4, 0xE9, 0xF0)))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.projects.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(24.0);
                        ui.label(RichText::new("还没有项目，拖入文件 / 文件夹或点击「选择文件」").color(TEXT_WEAK));
                        ui.add_space(24.0);
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| {
                            let mut remove: Option<usize> = None;
                            for (i, item) in self.projects.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(if item.is_dir { "📁" } else { "📄" })
                                            .size(16.0),
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&item.name).strong().color(TEXT_MAIN));
                                        let meta = if item.is_dir {
                                            format!(
                                                "文件夹 · {} · {}个文件",
                                                zip3f::human_size(item.size),
                                                item.files
                                            )
                                        } else {
                                            format!("文件 · {}", zip3f::human_size(item.size))
                                        };
                                        ui.label(RichText::new(meta).size(11.0).color(TEXT_WEAK));
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(RichText::new("✕").color(TEXT_WEAK))
                                                    .fill(egui::Color32::TRANSPARENT)
                                                    .frame(false),
                                            )
                                            .on_hover_text("移除该项目")
                                            .clicked()
                                        {
                                            remove = Some(i);
                                        }
                                    });
                                });
                                ui.separator();
                            }
                            if let Some(i) = remove {
                                self.projects.remove(i);
                                self.out.clear();
                            }
                        });
                }
            });

        ui.add_space(12.0);
        // 下：压缩设置（全宽，控件横向分组）
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(Stroke::new(1.0, Color32::from_rgb(0xE4, 0xE9, 0xF0)))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // 行1：格式 + 级别
                ui.horizontal(|ui| {
                    ui.label(RichText::new("压缩格式").strong().color(TEXT_MAIN));
                    egui::ComboBox::from_id_salt("fmt_combo")
                        .selected_text(RichText::new(&self.fmt).color(TEXT_MAIN))
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for f in ARCHIVE_FMTS {
                                ui.selectable_value(&mut self.fmt, f.to_string(), f);
                            }
                            ui.separator();
                            for f in SINGLE_FMTS {
                                ui.selectable_value(&mut self.fmt, f.to_string(), f);
                            }
                        });
                    ui.add_space(24.0);
                    ui.label(RichText::new("压缩级别").strong().color(TEXT_MAIN));
                    for (lvl, tip) in [
                        (zip3f::Level::Fast, "速度优先"),
                        (zip3f::Level::Balanced, "默认推荐"),
                        (zip3f::Level::Small, "体积优先"),
                    ] {
                        let selected = self.level == lvl;
                        let btn = egui::Button::new(
                            RichText::new(lvl.name())
                                .strong()
                                .color(if selected { Color32::WHITE } else { TEXT_MAIN }),
                        )
                        .fill(if selected { BRAND_BLUE } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0, Color32::from_rgb(0xC7, 0xDD, 0xFA)))
                        .corner_radius(6);
                        if ui.add(btn).on_hover_text(tip).clicked() {
                            self.level = lvl;
                        }
                    }
                });
                ui.add_space(12.0);
                // 行2：密码 + 保存到
                ui.horizontal(|ui| {
                    ui.label(RichText::new("设置密码").strong().color(TEXT_MAIN));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.password)
                            .hint_text("可选，仅 ZIP 格式支持 AES 加密")
                            .desired_width(180.0)
                            .text_color(TEXT_MAIN),
                    );
                    ui.label(
                        RichText::new(if self.password.is_empty() { "未设置" } else { "已设置" })
                            .size(11.0)
                            .color(if self.password.is_empty() { TEXT_WEAK } else { BRAND_BLUE_DARK }),
                    );
                    ui.add_space(24.0);
                    ui.label(RichText::new("保存到").strong().color(TEXT_MAIN));
                    let auto = self.default_archive_path();
                    let hint = if self.out.is_empty() {
                        auto.display().to_string()
                    } else {
                        "覆盖默认位置".to_string()
                    };
                    ui.add(
                        egui::TextEdit::singleline(&mut self.out)
                            .hint_text(hint)
                            .desired_width(220.0)
                            .text_color(TEXT_MAIN),
                    );
                    if self.plain_button(ui, "浏览…").clicked() {
                        self.pick(PickTarget::OutPath);
                    }
                });
                if self.out.is_empty() {
                    ui.label(
                        RichText::new(format!("默认保存: {}", self.default_archive_path().display()))
                            .size(11.0)
                            .color(TEXT_WEAK),
                    );
                }
                ui.add_space(8.0);
                // 分卷大小（仅 ZIP；超出分卷大小自动分段）
                ui.horizontal(|ui| {
                    ui.label(RichText::new("分卷大小").strong().color(TEXT_MAIN));
                    for (mode, tip) in [
                        ("none", "不分卷"),
                        ("100MB", "100 MB"),
                        ("500MB", "500 MB"),
                        ("1GB", "1 GB"),
                        ("2GB", "2 GB"),
                        ("custom", "自定义"),
                    ] {
                        let selected = self.split_mode == mode;
                        let btn = egui::Button::new(
                            RichText::new(tip)
                                .strong()
                                .color(if selected { Color32::WHITE } else { TEXT_MAIN }),
                        )
                        .fill(if selected { BRAND_BLUE } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0, Color32::from_rgb(0xC7, 0xDD, 0xFA)))
                        .corner_radius(6);
                        if ui.add(btn).clicked() {
                            self.split_mode = mode.to_string();
                        }
                    }
                    if self.split_mode == "custom" {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.split_input)
                                .hint_text("如 100M / 2G")
                                .desired_width(110.0)
                                .text_color(TEXT_MAIN),
                        );
                    }
                });
                ui.label(
                    RichText::new("仅 ZIP 格式支持；超出分卷大小自动生成 名称.zip.001/.002…，解压时自动合并")
                        .size(11.0)
                        .color(TEXT_WEAK),
                );
                ui.add_space(16.0);
                // 行3：开始压缩（居中）
                ui.vertical_centered(|ui| {
                    let btn = egui::Button::new(
                        RichText::new("开始压缩").strong().size(15.0).color(Color32::WHITE),
                    )
                    .fill(BRAND_BLUE)
                    .corner_radius(8)
                    .min_size(Vec2::new(180.0, 38.0));
                    if ui.add(btn).clicked() {
                        self.spawn_compress();
                    }
                });
            });
    }

    /// 解压内容预览
    fn ui_extract(&mut self, ui: &mut egui::Ui) {
        // 提前克隆所需信息，避免借用冲突
        let arc_name = self
            .extract
            .as_ref()
            .map(|s| {
                s.path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        let info = self.extract.as_ref().and_then(|s| s.info.clone());

        if self.extract.is_none() {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("还没有压缩包，把压缩包拖进来开始解压").color(TEXT_WEAK));
            });
            return;
        }

        ui.label(
            RichText::new(format!("解压 {}", arc_name))
                .size(20.0)
                .strong()
                .color(TEXT_MAIN),
        );
        ui.add_space(10.0);

        // 解压错误提示（如密码错误）：醒目红色，位于页面上方
        if let Some(err) = &self.extract.as_ref().and_then(|s| s.err.clone()) {
            egui::Frame::new()
                .fill(Color32::from_rgb(0xFB, 0xEA, 0xEA))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0xE0, 0x8A, 0x8A)))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("⚠ {err}"))
                            .size(13.0)
                            .strong()
                            .color(Color32::from_rgb(0xC0, 0x2B, 0x2B)),
                    );
                });
            ui.add_space(8.0);
        }

        // 普通提示（如拖入追加结果）
        if let Some(notice) = &self.extract.as_ref().and_then(|s| s.notice.clone()) {
            egui::Frame::new()
                .fill(Color32::from_rgb(0xEE, 0xF5, 0xFF))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0xBB, 0xD7, 0xFA)))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("ℹ {notice}"))
                            .size(13.0)
                            .color(BRAND_BLUE_DARK),
                    );
                });
            ui.add_space(8.0);
        }

        // 上：包信息 + 目录树（全宽）
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(Stroke::new(1.0, Color32::from_rgb(0xE4, 0xE9, 0xF0)))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &info {
                    None => {
                        ui.vertical_centered(|ui| {
                            ui.add_space(30.0);
                            ui.spinner();
                            ui.label(RichText::new("正在读取压缩包内容…").color(TEXT_WEAK));
                            ui.add_space(30.0);
                        });
                    }
                    Some(Ok(info)) => {
                        let enc_txt = match info.encrypted {
                            Some(true) => "已加密",
                            Some(false) => "未加密",
                            None => "加密状态未知",
                        };
                        // 头部：归档名 + 元信息 chips
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("📦").size(17.0));
                            let name = self
                                .extract
                                .as_ref()
                                .map(|s| s.path.file_name().map(|f| f.to_string_lossy().to_string()))
                                .flatten()
                                .unwrap_or_else(|| "压缩包".to_string());
                            ui.label(
                                RichText::new(name)
                                    .size(16.0)
                                    .strong()
                                    .color(TEXT_MAIN),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let enc_color = match info.encrypted {
                                    Some(true) => DANGER_RED,
                                    _ => Color32::from_rgb(0x2E, 0x8B, 0x57),
                                };
                                Self::chip(ui, enc_txt, enc_color);
                                Self::chip(ui, format!("{}个文件", info.files), TEXT_MAIN);
                                Self::chip(ui, zip3f::human_size(info.size), TEXT_MAIN);
                                Self::chip(ui, info.format.describe(), BRAND_BLUE_DARK);
                            });
                        });
                        ui.add_space(8.0);
                        // 提示行
                        egui::Frame::new()
                            .fill(Color32::from_rgb(0xF5, 0xF8, 0xFC))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(
                                        "⇄ 拖出文件 / 文件夹到桌面或资源管理器，松手即解压到该位置　·　拖入文件可追加到压缩包（仅未加密 zip）",
                                    )
                                    .size(11.5)
                                    .color(TEXT_WEAK),
                                );
                            });
                        ui.add_space(10.0);
                        let mut drag_out: Option<DragOutReq> = None;
                        let mut selected: Option<String> = None;
                        egui::ScrollArea::vertical()
                            .id_salt("preview_tree")
                            .auto_shrink(egui::Vec2b::new(false, true))
                            .max_height(280.0)
                            .show(ui, |ui| {
                                Self::ui_tree(
                                    ui,
                                    &info.tree,
                                    String::new(),
                                    0,
                                    &mut drag_out,
                                    &mut selected,
                                );
                            });
                        // 回写选中状态
                        if let Some(st) = &mut self.extract {
                            st.selected = selected;
                        }
                        if let Some(req) = drag_out.take() {
                            self.start_drag_out(req);
                        }
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(format!("读取失败: {e}")).color(DANGER_RED));
                    }
                }
            });

        ui.add_space(12.0);
        // 下：解压选项（全宽，控件横向分组）
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(Stroke::new(1.0, Color32::from_rgb(0xE4, 0xE9, 0xF0)))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("解压位置").strong().size(14.0).color(TEXT_MAIN));
                        ui.add_space(8.0);
                        // 解压方式：分段按钮（选中蓝底）
                        ui.horizontal(|ui| {
                            let same = self.extract.as_ref().unwrap().dest_mode == DestMode::SameName;
                            if Self::seg_opt(ui, "新建同名文件夹", same).clicked() {
                                self.extract.as_mut().unwrap().dest_mode = DestMode::SameName;
                            }
                            ui.add_space(4.0);
                            let cur = self.extract.as_ref().unwrap().dest_mode == DestMode::Current;
                            if Self::seg_opt(ui, "解压到当前文件夹", cur).clicked() {
                                self.extract.as_mut().unwrap().dest_mode = DestMode::Current;
                            }
                            ui.add_space(4.0);
                            let custom = self.extract.as_ref().unwrap().dest_mode == DestMode::Custom;
                            if Self::seg_opt(ui, "自定义目录", custom).clicked() {
                                self.extract.as_mut().unwrap().dest_mode = DestMode::Custom;
                            }
                        });
                        ui.add_space(10.0);
                        // 自定义目录：路径输入 + 浏览按钮（默认显示当前目标）
                        let is_custom = self.extract.as_ref().unwrap().dest_mode == DestMode::Custom;
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.extract.as_mut().unwrap().custom_dest)
                                    .hint_text(if is_custom {
                                        "选择解压到的文件夹"
                                    } else {
                                        "解压到新建同名文件夹 / 当前文件夹"
                                    })
                                    .desired_width(360.0)
                                    .text_color(TEXT_MAIN),
                            );
                            if self.plain_button(ui, "浏览…").clicked() {
                                self.pick(PickTarget::ExtractPath);
                            }
                        });
                        ui.add_space(6.0);
                        let out = self.extract_output();
                        ui.label(
                            RichText::new(format!("将解压到: {}", out.display()))
                                .size(11.0)
                                .color(TEXT_WEAK),
                        );
                    });
                    // 加密包：显示密码输入
                    let need_pw = matches!(&info, Some(Ok(i)) if i.encrypted != Some(false));
                    if need_pw {
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.label(RichText::new("解压密码").strong().color(TEXT_MAIN));
                            ui.add_space(6.0);
                            let is_enc = matches!(&info, Some(Ok(i)) if i.encrypted == Some(true));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.extract.as_mut().unwrap().password)
                                    .hint_text(if is_enc {
                                        "该压缩包已加密，请输入密码"
                                    } else {
                                        "该压缩包可能加密，请输入密码"
                                    })
                                    .desired_width(200.0)
                                    .password(true)
                                    .text_color(TEXT_MAIN),
                            );
                        });
                    }
                    // 按钮：推至右侧
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ready = matches!(&self.extract.as_ref().unwrap().info, Some(Ok(_)));
                        let btn = egui::Button::new(
                            RichText::new("开始解压").strong().size(15.0).color(Color32::WHITE),
                        )
                        .fill(BRAND_BLUE)
                        .corner_radius(8)
                        .min_size(Vec2::new(160.0, 36.0));
                        if ui.add_enabled(ready, btn).on_hover_text(if ready { "" } else { "等待内容加载…" }).clicked() {
                            self.spawn_extract();
                        }
                    });
                });
            });
    }

    /// 元信息小标签（chips）
    fn chip(ui: &mut egui::Ui, text: impl Into<String>, color: Color32) {
        egui::Frame::new()
            .fill(Color32::from_rgb(0xEE, 0xF4, 0xFB))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(9, 3))
            .show(ui, |ui| {
                ui.label(RichText::new(text.into()).size(11.0).color(color));
            });
    }

    /// 解压方式分段按钮（选中品牌蓝底 + 白字）
    fn seg_opt(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
        let text_color = if selected {
            Color32::WHITE
        } else {
            TEXT_MAIN
        };
        let fill = if selected {
            BRAND_BLUE
        } else {
            Color32::TRANSPARENT
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(7)
            .inner_margin(egui::Margin::symmetric(12, 5))
            .show(ui, |ui| {
                ui.selectable_label(selected, RichText::new(label).color(text_color))
            })
            .inner
    }

    /// 递归渲染预览目录树；文件/目录条目支持按住拖出（drag_out 收集请求），
    /// 文件行支持点击选中（selected 回写压缩包内路径）
    fn ui_tree(
        ui: &mut egui::Ui,
        nodes: &[zip3f::PreviewNode],
        path: String,
        depth: usize,
        drag_out: &mut Option<DragOutReq>,
        selected: &mut Option<String>,
    ) {
        for n in nodes {
            let child_path = if path.is_empty() {
                n.name.clone()
            } else {
                format!("{path}/{}", n.name)
            };
            if n.is_dir {
                let files_txt = if n.files > 0 {
                    format!("{}个文件", n.files)
                } else {
                    "空".to_string()
                };
                let dir_id = ui.make_persistent_id(("tree", &child_path));
                let mut open = ui.data_mut(|d| d.get_persisted::<bool>(dir_id).unwrap_or(false));
                ui.add_space(1.0);
                // 目录行：展开箭头 + 名字 + 右侧「文件数 · 大小」（与文件行大小列对齐）
                let row = ui
                    .horizontal(|ui| {
                        ui.label(
                            RichText::new(if open { "▼" } else { "▶" })
                                .size(10.0)
                                .color(TEXT_WEAK),
                        );
                        ui.label(RichText::new(format!("📁 {}", n.name)).strong().color(TEXT_MAIN));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} · {}", files_txt, zip3f::human_size(n.size)))
                                    .size(11.0)
                                    .color(TEXT_WEAK),
                            );
                        });
                    })
                    .response;
                let row_resp = row.interact(egui::Sense::click_and_drag());
                if row_resp.clicked() {
                    open = !open;
                    ui.data_mut(|d| d.insert_persisted(dir_id, open));
                }
                if row_resp.drag_started() {
                    let mut files: Vec<(String, String, u64)> = Vec::new();
                    Self::collect_dir_files(&n.children, &child_path, &mut files);
                    if !files.is_empty() {
                        *drag_out = Some(DragOutReq { files });
                    }
                }
                if open {
                    ui.indent(dir_id, |ui| {
                        Self::ui_tree(ui, &n.children, child_path.clone(), depth + 1, drag_out, selected);
                    });
                }
            } else {
                let is_sel = selected.as_ref().is_some_and(|s| s == &child_path);
                // Frame 背景（选中蓝）在内容之后绘制，布局与普通 horizontal 一致
                let inner = egui::Frame::new()
                    .fill(if is_sel {
                        BRAND_BLUE
                    } else {
                        Color32::TRANSPARENT
                    })
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("📄").size(12.0));
                            ui.label(
                                RichText::new(&n.name)
                                    .size(13.0)
                                    .color(if is_sel { Color32::WHITE } else { TEXT_MAIN }),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if n.size > 0 {
                                        ui.label(
                                            RichText::new(zip3f::human_size(n.size))
                                                .size(11.0)
                                                .color(if is_sel {
                                                    Color32::WHITE
                                                } else {
                                                    TEXT_WEAK
                                                }),
                                        );
                                    }
                                },
                            );
                        })
                        .response
                    })
                    .inner;
                let resp = inner.interact(egui::Sense::click_and_drag());
                if resp.clicked() {
                    *selected = Some(child_path.clone());
                }
                if resp.drag_started() {
                    *drag_out = Some(DragOutReq {
                        files: vec![(child_path.clone(), child_path.clone(), n.size)],
                    });
                }
            }
        }
    }

    /// 收集目录子树内全部文件条目（压缩包内路径, 显示路径, 大小）
    fn collect_dir_files(
        nodes: &[zip3f::PreviewNode],
        prefix: &str,
        out: &mut Vec<(String, String, u64)>,
    ) {
        for n in nodes {
            let p = if prefix.is_empty() {
                n.name.clone()
            } else {
                format!("{prefix}/{}", n.name)
            };
            if n.is_dir {
                Self::collect_dir_files(&n.children, &p, out);
            } else {
                out.push((p.clone(), p.clone(), n.size));
            }
        }
    }

    /// 压缩 / 解压进行中：大百分比 + 速度 + 计数 + 当前文件 + 取消
    fn ui_progress(&mut self, ui: &mut egui::Ui) {
        let action = self.task_kind.unwrap_or("任务");
        let progress = self.progress.clone();
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(format!("正在{}", action))
                    .size(22.0)
                    .strong()
                    .color(TEXT_MAIN),
            );
            ui.add_space(16.0);
            // 大百分比
            if let Some(p) = &progress {
                if let Some(f) = p.fraction() {
                    let f = f.clamp(0.0, 1.0);
                    ui.label(
                        RichText::new(format!("{:.0}%", f * 100.0))
                            .size(56.0)
                            .strong()
                            .color(BRAND_BLUE),
                    );
                    ui.add_space(8.0);
                    ui.add(
                        egui::ProgressBar::new(f)
                            .desired_width(420.0)
                            .fill(BRAND_BLUE)
                            .desired_height(12.0),
                    );
                } else {
                    ui.label(RichText::new("处理中…").size(30.0).color(TEXT_WEAK));
                    ui.add_space(8.0);
                    ui.spinner();
                }
                ui.add_space(16.0);
                // 速度（左） + 已/总（右）
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 440.0) / 2.0);
                    let speed_txt = match self.speed {
                        Some(s) if s >= 0.0 => format!("{:.1} MB/s", s),
                        _ => "—".to_string(),
                    };
                    ui.label(RichText::new(speed_txt).size(13.0).color(TEXT_MAIN));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if p.bytes_total > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} / {}",
                                    zip3f::human_size(p.bytes_done),
                                    zip3f::human_size(p.bytes_total)
                                ))
                                .size(13.0)
                                .color(TEXT_MAIN),
                            );
                        } else if p.files_total > 0 {
                            ui.label(
                                RichText::new(format!("文件 {}/{}", p.files_done, p.files_total))
                                    .size(13.0)
                                    .color(TEXT_MAIN),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!("已处理 {}", zip3f::human_size(p.bytes_done)))
                                    .size(13.0)
                                    .color(TEXT_MAIN),
                            );
                        }
                    });
                });
                ui.add_space(20.0);
                if !p.file.is_empty() {
                    ui.label(
                        RichText::new(format!("正在{}：{}", action, p.file))
                            .size(13.0)
                            .color(TEXT_WEAK),
                    );
                }
            }
            ui.add_space(30.0);
            // 取消任务
            if ui
                .add(
                    egui::Button::new(RichText::new("取消任务").strong().color(Color32::WHITE))
                        .fill(DANGER_RED)
                        .corner_radius(8)
                        .min_size(Vec2::new(140.0, 36.0)),
                )
                .clicked()
            {
                if let Some(c) = &self.cancel {
                    c.store(true, Ordering::Relaxed);
                    self.status = "正在取消，请稍候…".to_string();
                }
            }
        });
    }

    /// 完成态：绿色对勾 + 大标题
    fn ui_done(&mut self, ui: &mut egui::Ui) {
        let done = self.done.clone();
        if let Some(d) = done {
            ui.add_space(46.0);
            ui.vertical_centered(|ui| {
                if d.ok {
                    // 绿色圆形 + 白色对勾
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(96.0, 96.0), egui::Sense::hover());
                    let c = rect.center();
                    let p = ui.painter();
                    p.circle_filled(c, 44.0, SUCCESS_GREEN);
                    let s = 44.0 * 0.30;
                    let a = c + Vec2::new(-s * 1.25, 0.0);
                    let b = c + Vec2::new(-s * 0.15, s * 0.95);
                    let d2 = c + Vec2::new(s * 1.45, -s * 0.75);
                    p.line_segment([a, b], Stroke::new(7.0, Color32::WHITE));
                    p.line_segment([b, d2], Stroke::new(7.0, Color32::WHITE));
                } else {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(96.0, 96.0), egui::Sense::hover());
                    let c = rect.center();
                    let p = ui.painter();
                    p.circle_filled(c, 44.0, DANGER_RED);
                    p.text(
                        c,
                        egui::Align2::CENTER_CENTER,
                        "!",
                        egui::FontId::proportional(52.0),
                        Color32::WHITE,
                    );
                }
                ui.add_space(16.0);
                ui.label(
                    RichText::new(&d.title)
                        .size(30.0)
                        .strong()
                        .color(if d.ok { TEXT_MAIN } else { DANGER_RED }),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(&d.msg).size(13.0).color(TEXT_WEAK));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(d.output.display().to_string())
                        .size(12.0)
                        .color(BRAND_BLUE_DARK),
                );
                ui.add_space(26.0);
                ui.horizontal(|ui| {
                    let spacing = 12.0;
                    let btn_w = 150.0;
                    ui.add_space((ui.available_width() - btn_w * 2.0 - spacing) / 2.0);
                    if d.ok {
                        if self
                            .primary_button(ui, "打开位置")
                            .on_hover_text("在资源管理器中打开输出位置")
                            .clicked()
                        {
                            open_in_explorer(&d.output);
                        }
                    }
                    let btn = egui::Button::new(
                        RichText::new("返回主页").strong().size(14.0).color(Color32::WHITE),
                    )
                    .fill(BRAND_BLUE)
                    .corner_radius(8)
                    .min_size(Vec2::new(150.0, 34.0));
                    if ui.add(btn).clicked() {
                        self.view = View::Home;
                        self.done = None;
                        self.extract = None;
                        self.projects.clear();
                        self.out.clear();
                        self.status = "就绪。把文件、文件夹或压缩包拖进来即可。".to_string();
                    }
                });
            });
        }
    }

    // -----------------------------------------------------------------------
    // 小工具：按钮
    // -----------------------------------------------------------------------

    fn primary_button(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        ui.add(
            egui::Button::new(RichText::new(text).strong().color(BRAND_BLUE_DARK))
                .fill(Color32::from_rgb(0xEC, 0xF3, 0xFF))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0xC7, 0xDD, 0xFA)))
                .corner_radius(6)
                .min_size(Vec2::new(100.0, 32.0)),
        )
    }

    fn plain_button(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        ui.add(
            egui::Button::new(RichText::new(text).color(TEXT_MAIN))
                .fill(Color32::from_rgb(0xF6, 0xF8, 0xFB))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0xE0, 0xE6, 0xEE)))
                .corner_radius(6),
        )
    }
}

/// 解析分卷大小文本：纯数字=字节；支持 K/M/G 后缀（1024 进制）
fn parse_split_input(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (num, mult) = match s.to_ascii_lowercase().chars().last() {
        Some('k') => (&s[..s.len() - 1], 1024u64),
        Some('m') => (&s[..s.len() - 1], 1024u64 * 1024),
        Some('g') => (&s[..s.len() - 1], 1024u64 * 1024 * 1024),
        _ => (s, 1u64),
    };
    num.trim().parse::<u64>().ok().map(|v| v * mult)
}

impl eframe::App for GuiApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // OLE 拖放进行中：DoDragDrop 模态循环派发的重绘会导致本函数重入，
        // 此时直接返回，避免 egui 内部状态被并发修改
        if DRAGGING.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.poll(ctx);
        self.handle_dropped(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // OLE 拖放进行中：跳过重入的重绘，避免 egui 状态被并发修改
        if DRAGGING.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(LIGHT_BG).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                self.ui_content(ui);
            });

        // 底部状态栏
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(STATUS_BG)
                    .inner_margin(egui::Margin::symmetric(12, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.busy {
                        ui.spinner();
                    }
                    ui.label(RichText::new(&self.status).color(TEXT_MAIN));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("v{} · 3F-ZIP 压缩/解压工具", env!("CARGO_PKG_VERSION")))
                                .size(11.0)
                                .weak()
                                .color(TEXT_WEAK),
                        );
                    });
                });
            });
    }
}

// ---------------------------------------------------------------------------
// 工具函数
// ---------------------------------------------------------------------------

/// 是否为可识别的压缩包扩展名
fn is_archive_path(p: &Path) -> bool {    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    [
        ".zip", ".7z", ".rar", ".tar", ".gz", ".gzip", ".bz2", ".xz", ".zst", ".zstd", ".tgz",
        ".tbz2", ".tbz", ".txz", ".tzst",
    ]
    .iter()
    .any(|ext| name.ends_with(ext))
}

/// 在资源管理器中打开路径（存在则选中，否则打开父目录）
fn open_in_explorer(path: &Path) {
    if path.exists() {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    } else if let Some(p) = path.parent() {
        let _ = std::process::Command::new("explorer").arg(p).spawn();
    }
}

/// 加载系统中文字体（微软雅黑等），避免中文显示为方块
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    const CANDIDATES: [&str; 5] = [
        // 等线 DengXian：数字为等宽制表数字、英文与中文基线协调，
        // 中英数字混排时对齐效果最好（TTF 单文件，解析可靠）
        "C:\\Windows\\Fonts\\Deng.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\simsun.ttc",
        "C:\\Windows\\Fonts\\msyhl.ttc",
    ];
    let mut log = String::new();
    for path in CANDIDATES {
        match std::fs::read(path) {
            Ok(bytes) => {
                fonts
                    .font_data
                    .insert("zh_cn".to_owned(), egui::FontData::from_owned(bytes).into());
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    if let Some(list) = fonts.families.get_mut(&family) {
                        if !list.iter().any(|f| f == "zh_cn") {
                            // 雅黑置于最前：其自带英文/数字字形，
                            // 使同一行内的中文、数字、英文使用同一字体族，基线对齐
                            list.insert(0, "zh_cn".to_owned());
                        }
                    }
                }
                log += &format!("loaded zh_cn from: {path}\n");
                break;
            }
            Err(e) => log += &format!("FAIL {path}: {e}\n"),
        }
    }
    // 加载系统 Emoji 字体（seguiemj），让 📁📄✅ 等图标正常显示
    const EMOJI_FONTS: [&str; 2] = [
        "C:\\Windows\\Fonts\\seguiemj.ttf",
        "C:\\Windows\\Fonts\\Segoe UI Emoji.ttf",
    ];
    for path in EMOJI_FONTS {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("emoji".to_owned(), egui::FontData::from_owned(bytes).into());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                if let Some(list) = fonts.families.get_mut(&family) {
                    if !list.iter().any(|f| f == "emoji") {
                        list.insert(0, "emoji".to_owned());
                    }
                }
            }
            break;
        }
    }
    log += &format!(
        "proportional: {:?}\nmonospace: {:?}\n",
        fonts.families.get(&egui::FontFamily::Proportional),
        fonts.families.get(&egui::FontFamily::Monospace)
    );
    let _ = std::fs::write("D:\\dev\\software\\7zip\\fonts.log", log);
    ctx.set_fonts(fonts);
}

/// 全局样式：品牌蓝白主题
fn setup_style(ctx: &egui::Context) {
    let mut style = (*ctx.style_of(egui::Theme::Light)).clone();
    // 禁用 Label 文本选择：否则按下拖动文本会变成选字（I-beam 光标），
    // 抢占文件/文件夹行的拖拽手势
    style.interaction.selectable_labels = false;
    style.visuals = egui::Visuals::light();
    style.visuals.panel_fill = LIGHT_BG;
    style.visuals.window_fill = CARD_BG;
    style.visuals.window_stroke = Stroke::new(1.0, Color32::from_rgb(0xD8, 0xE0, 0xEB));
    style.visuals.selection.bg_fill = BRAND_BLUE;
    style.visuals.selection.stroke = Stroke::new(1.0, BRAND_BLUE_DARK);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_MAIN);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xE0, 0xE6, 0xEE));
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_MAIN);
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xF2, 0xF5, 0xFA);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xD9, 0xE2, 0xED));
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, BRAND_BLUE_DARK);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xE7, 0xEF, 0xFC);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BRAND_BLUE);
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, BRAND_BLUE_DARK);
    style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0xD3, 0xE4, 0xFB);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, BRAND_BLUE);
    style.visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT_MAIN);
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);
    ctx.set_style_of(egui::Theme::Light, style);
}

fn main() -> eframe::Result<()> {
    // 启动/运行异常兜底：写入日志并弹出错误对话框（避免 Win10 等环境静默无反应）
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("3F-ZIP 发生错误:\n{info}\n\n详细信息已写入 error.log");
        let _ = std::fs::write(error_log_path(), format!("{info}"));
        show_error_dialog(&msg);
    }));

    let args: Vec<String> = std::env::args().collect();
    let mut auto: Option<AutoTask> = None;
    if args.len() >= 3
        && (args[1].eq_ignore_ascii_case("compress")
            || args[1].eq_ignore_ascii_case("extract")
            || args[1].eq_ignore_ascii_case("open"))
    {
        let mut out: Option<String> = None;
        let mut i = 3;
        while i < args.len() {
            if (args[i] == "-o" || args[i] == "--output") && i + 1 < args.len() {
                out = Some(args[i + 1].clone());
                i += 2;
            } else {
                i += 1;
            }
        }
        auto = Some(AutoTask {
            action: args[1].clone(),
            path: args[2].clone(),
            out,
        });
    }

    // 渲染器：优先 glow（OpenGL，兼容性好）；失败自动回退 wgpu（DX12/WARP）。
    // 个别机器 wgpu 初始化会原生崩溃（0xC0000005，如 GPU 被其他程序占用/虚拟显示器），glow 更稳；
    // 无 GPU 驱动的老机器 glow 可能初始化失败，此时回退 wgpu/WARP 软件渲染兜底。
    let try_renderers: Vec<eframe::Renderer> = vec![eframe::Renderer::Glow, eframe::Renderer::Wgpu];
    let app_factory = |auto: Option<AutoTask>| {
        Box::new(
            move |cc: &eframe::CreationContext<'_>| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
                Ok(Box::new(GuiApp::new(cc, auto)))
            },
        )
    };

    for renderer in &try_renderers {
        let options = eframe::NativeOptions {
            renderer: *renderer,
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([900.0, 620.0])
                .with_min_inner_size([720.0, 480.0])
                .with_title("3F-ZIP 压缩 / 解压工具")
                .with_icon(load_window_icon()),
            ..Default::default()
        };
        match eframe::run_native("3F-ZIP", options, app_factory(auto.clone())) {
            Ok(_) => return Ok(()),
            Err(e) => {
                // 最后一个渲染器也失败：弹窗提示
                if *renderer == *try_renderers.last().unwrap() {
                    let msg = format!("3F-ZIP 启动失败:\n{e}\n\n详细信息已写入 error.log");
                    let _ = std::fs::write(error_log_path(), format!("{e}"));
                    show_error_dialog(&msg);
                    return Err(e);
                }
            }
        }
    }
    unreachable!()
}

/// 错误日志路径（程序目录，安装版位于 %LOCALAPPDATA%\Programs\3F-ZIP\）
fn error_log_path() -> std::path::PathBuf {
    std::env::current_exe()
        .map(|p| p.with_file_name("error.log"))
        .unwrap_or_else(|_| std::path::PathBuf::from("error.log"))
}

/// 系统是否为 Windows 10 或更高（用 RtlGetVersion，兼容 Win7 无 manifest 的情况）
fn is_win10_or_later() -> bool {
    #[allow(non_snake_case)]
    #[repr(C)]
    struct OSVERSIONINFOW {
        dwOSVersionInfoSize: u32,
        dwMajorVersion: u32,
        dwMinorVersion: u32,
        dwBuildNumber: u32,
        dwPlatformId: u32,
        szCSDVersion: [u16; 128],
    }
    unsafe extern "system" {
        fn RtlGetVersion(lp: *mut OSVERSIONINFOW) -> i32;
    }
    let mut v = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        dwMajorVersion: 0,
        dwMinorVersion: 0,
        dwBuildNumber: 0,
        dwPlatformId: 0,
        szCSDVersion: [0; 128],
    };
    let status = unsafe { RtlGetVersion(&mut v) };
    status == 0 && v.dwMajorVersion >= 10
}

/// 弹出原生错误对话框（不依赖 GUI 后端，任何启动失败场景都可显示）
fn show_error_dialog(msg: &str) {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = std::ffi::OsStr::new(msg).encode_wide().chain(Some(0)).collect();
    let title: Vec<u16> = std::ffi::OsStr::new("3F-ZIP 错误").encode_wide().chain(Some(0)).collect();
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *const (), text: *const u16, caption: *const u16, u_type: u32) -> i32;
    }
    unsafe {
        MessageBoxW(std::ptr::null(), wide.as_ptr(), title.as_ptr(), 0x10);
    }
}

/// 读取品牌图标（assets/app.ico）并转为窗口图标数据（标题栏 + 任务栏）。
/// 失败时返回默认图标（不影响启动）。
fn load_window_icon() -> egui::IconData {
    let ico_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/app.ico");
    match image::open(&ico_path) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData::default(),
    }
}
