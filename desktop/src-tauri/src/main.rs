// 3F-ZIP 桌面端主进程（Tauri 2）
//
// 职责：
// 1. 向前端暴露压缩 / 解压 / 预览 / 拖拽 / 文件选择等命令
// 2. 把核心库 zip3f 的进度回调转成 Tauri 事件推给前端
// 3. 处理右键菜单传入的命令行参数（extract / compress / open）
// 4. 从窗口拖出文件到资源管理器（OLE 拖放）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use zip3f::format::Format;
use zip3f::{Level, PreviewNode, TaskSummary};

// ---------------------------------------------------------------------------
// 任务取消登记表
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Tasks(Mutex<HashMap<String, Arc<AtomicBool>>>);

// ---------------------------------------------------------------------------
// 前端数据结构
// ---------------------------------------------------------------------------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressDto {
    id: String,
    stage: String,
    file: String,
    files_done: usize,
    files_total: usize,
    bytes_done: u64,
    bytes_total: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SummaryDto {
    action: String,
    format: String,
    output: String,
    files: usize,
    bytes_in: u64,
    bytes_out: u64,
    duration: f64,
}

impl From<TaskSummary> for SummaryDto {
    fn from(s: TaskSummary) -> Self {
        Self {
            action: s.action.to_string(),
            format: s.format,
            output: s.output.display().to_string(),
            files: s.files,
            bytes_in: s.bytes_in,
            bytes_out: s.bytes_out,
            duration: s.duration.as_secs_f64(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeDto {
    name: String,
    dir: bool,
    size: u64,
    files: usize,
    /// 包内完整路径（用于拖出 / 定位）
    path: String,
    children: Vec<NodeDto>,
}

fn node_to_dto(n: &PreviewNode, prefix: &str) -> NodeDto {
    let path = if prefix.is_empty() {
        n.name.clone()
    } else {
        format!("{}/{}", prefix.trim_end_matches('/'), n.name)
    };
    NodeDto {
        name: n.name.clone(),
        dir: n.is_dir,
        size: n.size,
        files: n.files,
        path: path.clone(),
        children: n.children.iter().map(|c| node_to_dto(c, &path)).collect(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveDto {
    path: String,
    name: String,
    format: String,
    format_text: String,
    size: u64,
    files: usize,
    bytes: u64,
    encrypted: bool,
    tree: Vec<NodeDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PathInfoDto {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
    archive: bool,
}

// ---------------------------------------------------------------------------
// 工具函数
// ---------------------------------------------------------------------------

fn format_key(f: Format) -> &'static str {
    match f {
        Format::Zip => "ZIP",
        Format::Tar => "TAR",
        Format::TarGz => "TAR.GZ",
        Format::TarBz2 => "TAR.BZ2",
        Format::TarXz => "TAR.XZ",
        Format::TarZst => "TAR.ZST",
        Format::Gz => "GZ",
        Format::Bz2 => "BZ2",
        Format::Xz => "XZ",
        Format::Zst => "ZST",
        Format::SevenZ => "7Z",
        Format::Rar => "RAR",
    }
}

fn base_name(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| p.to_string())
}

/// 目录大小与文件数（有上限，避免超大目录卡住界面）
fn dir_stat(path: &Path) -> (u64, usize) {
    let mut size = 0u64;
    let mut count = 0usize;
    for entry in walkdir::WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            size += entry.metadata().map(|m| m.len()).unwrap_or(0);
            count += 1;
            if count >= 200_000 {
                break;
            }
        }
    }
    (size, count)
}

/// 是否为压缩包（按扩展名粗判，含分卷 .001 段）
fn looks_archive(name: &str) -> bool {
    let n = name.to_lowercase();
    // 分卷段：xxx.zip.001 -> 去掉数字后缀后再判断
    let n = match n.rsplit_once('.') {
        Some((stem, ext)) if ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit()) => {
            stem.to_string()
        }
        _ => n,
    };
    const SUF: [&str; 20] = [
        ".zip", ".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tbz", ".tar.xz", ".txz",
        ".tar.zst", ".tzst", ".tar.zstd", ".gz", ".gzip", ".bz2", ".xz", ".zst", ".zstd", ".7z",
        ".rar",
    ];
    SUF.iter().any(|s| n.ends_with(s))
}

/// 输出文件扩展名（按格式）
fn ext_of_format(format: &str) -> &'static str {
    match format.to_lowercase().as_str() {
        "zip" => "zip",
        "tar" => "tar",
        "tar.gz" | "tgz" => "tar.gz",
        "tar.bz2" | "tbz2" => "tar.bz2",
        "tar.xz" | "txz" => "tar.xz",
        "tar.zst" | "tzst" => "tar.zst",
        "gz" | "gzip" => "gz",
        "bz2" => "bz2",
        "xz" => "xz",
        "zst" => "zst",
        _ => "zip",
    }
}

fn level_of(s: &str) -> Level {
    match s {
        "fast" => Level::Fast,
        "small" => Level::Small,
        _ => Level::Balanced,
    }
}

/// 轻量日志：写入 %LOCALAPPDATA%\3F-ZIP\app.log，便于远程排查“点了没反应”
fn app_log(msg: &str) {
    use std::io::Write;
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("3F-ZIP");
    let _ = std::fs::create_dir_all(&dir);
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("app.log"))
    {
        let _ = writeln!(f, "[{stamp}] {msg}");
    }
}

fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn reveal_impl(path: &str) {
    let p = Path::new(path);
    let mut cmd = std::process::Command::new("explorer");
    if p.is_file() {
        cmd.arg(format!("/select,\"{}\"", path));
    } else {
        cmd.arg(path);
    }
    let _ = no_window(&mut cmd).spawn();
}

// ---------------------------------------------------------------------------
// 命令：预览
// ---------------------------------------------------------------------------

fn preview_impl(path: &str) -> Result<ArchiveDto, String> {
    app_log(&format!("preview start: {path}"));
    match zip3f::extract::preview(Path::new(path)) {
        Ok(info) => {
            app_log(&format!(
                "preview ok: files={} bytes={} encrypted={:?}",
                info.files, info.bytes, info.encrypted
            ));
            Ok(ArchiveDto {
                path: path.to_string(),
                name: base_name(path),
                format: format_key(info.format).to_string(),
                format_text: info.format.describe().to_string(),
                size: info.size,
                files: info.files,
                bytes: info.bytes,
                encrypted: info.encrypted.unwrap_or(false),
                tree: info.tree.iter().map(|n| node_to_dto(n, "")).collect(),
            })
        }
        Err(e) => {
            app_log(&format!("preview fail: {path} -> {e}"));
            Err(e.to_string())
        }
    }
}

#[tauri::command]
async fn preview(path: String) -> Result<ArchiveDto, String> {
    tauri::async_runtime::spawn_blocking(move || preview_impl(&path))
        .await
        .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// 命令：路径信息（拖入 / 选择后分派用）
// ---------------------------------------------------------------------------

#[tauri::command]
async fn path_info(paths: Vec<String>) -> Result<Vec<PathInfoDto>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|p| {
                let pb = PathBuf::from(&p);
                let name = base_name(&p);
                let is_dir = pb.is_dir();
                let size = if is_dir {
                    dir_stat(&pb).0
                } else {
                    std::fs::metadata(&pb).map(|m| m.len()).unwrap_or(0)
                };
                PathInfoDto {
                    archive: !is_dir && looks_archive(&name),
                    path: p,
                    name,
                    is_dir,
                    size,
                }
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 命令：解压
// ---------------------------------------------------------------------------

#[tauri::command]
async fn extract_file(
    app: AppHandle,
    tasks: State<'_, Tasks>,
    id: String,
    path: String,
    dest: Option<String>,
    dest_mode: String,
    password: Option<String>,
) -> Result<SummaryDto, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    tasks.0.lock().unwrap().insert(id.clone(), cancel.clone());

    let dest_path: Option<PathBuf> = match dest_mode.as_str() {
        "current" => Path::new(&path).parent().map(|p| p.to_path_buf()),
        "custom" => dest.filter(|d| !d.trim().is_empty()).map(PathBuf::from),
        _ => None, // same：同名文件夹（核心库默认行为）
    };

    let app2 = app.clone();
    let id2 = id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let mut last = Instant::now() - Duration::from_millis(200);
        let mut cb = |p: &zip3f::Progress| {
            if last.elapsed() < Duration::from_millis(45) {
                return;
            }
            last = Instant::now();
            let _ = app2.emit(
                "task-progress",
                ProgressDto {
                    id: id2.clone(),
                    stage: p.stage.to_string(),
                    file: p.file.clone(),
                    files_done: p.files_done,
                    files_total: p.files_total,
                    bytes_done: p.bytes_done,
                    bytes_total: p.bytes_total,
                },
            );
        };
        zip3f::extract::run_with_progress_pw(
            Path::new(&path),
            dest_path.as_deref(),
            password.as_deref(),
            &cancel,
            &mut cb,
        )
        .map(SummaryDto::from)
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?;

    tasks.0.lock().unwrap().remove(&id);
    res
}

// ---------------------------------------------------------------------------
// 命令：压缩
// ---------------------------------------------------------------------------

#[tauri::command]
async fn compress_files(
    app: AppHandle,
    tasks: State<'_, Tasks>,
    id: String,
    inputs: Vec<String>,
    output: Option<String>,
    format: Option<String>,
    level: String,
    password: Option<String>,
    split: Option<u64>,
) -> Result<SummaryDto, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    tasks.0.lock().unwrap().insert(id.clone(), cancel.clone());

    let app2 = app.clone();
    let id2 = id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let paths: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
        let out = output.filter(|o| !o.trim().is_empty()).map(PathBuf::from);
        let pw = password.filter(|p| !p.is_empty());
        let mut last = Instant::now() - Duration::from_millis(200);
        let mut cb = |p: &zip3f::Progress| {
            if last.elapsed() < Duration::from_millis(45) {
                return;
            }
            last = Instant::now();
            let _ = app2.emit(
                "task-progress",
                ProgressDto {
                    id: id2.clone(),
                    stage: p.stage.to_string(),
                    file: p.file.clone(),
                    files_done: p.files_done,
                    files_total: p.files_total,
                    bytes_done: p.bytes_done,
                    bytes_total: p.bytes_total,
                },
            );
        };
        zip3f::compress::run_multi(
            &paths,
            out.as_deref(),
            format.as_deref(),
            level_of(&level),
            pw.as_deref(),
            split,
            &cancel,
            &mut cb,
        )
        .map(SummaryDto::from)
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?;

    tasks.0.lock().unwrap().remove(&id);
    res
}

// ---------------------------------------------------------------------------
// 命令：取消
// ---------------------------------------------------------------------------

#[tauri::command]
fn cancel_task(tasks: State<'_, Tasks>, id: String) -> bool {
    if let Some(flag) = tasks.0.lock().unwrap().get(&id) {
        flag.store(true, Ordering::Relaxed);
        true
    } else {
        false
    }
}

// ---------------------------------------------------------------------------
// 命令：文件选择对话框
// ---------------------------------------------------------------------------

#[tauri::command]
async fn pick_files() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择要压缩的文件")
            .pick_files()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_folder() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择文件夹")
            .pick_folder()
            .map(|p| p.display().to_string())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_save(default_name: String, format: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ext = ext_of_format(&format);
        rfd::FileDialog::new()
            .set_title("保存压缩包")
            .set_file_name(&default_name)
            .add_filter(ext.to_uppercase(), &[ext])
            .save_file()
            .map(|p| p.display().to_string())
    })
    .await
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 命令：默认输出路径
// ---------------------------------------------------------------------------

#[tauri::command]
fn default_output(input: String, format: String, dir: Option<String>) -> String {
    let p = Path::new(&input);
    let stem = if p.is_dir() {
        base_name(&input)
    } else {
        zip3f::format::strip_archive_ext(&base_name(&input))
    };
    let stem = if stem.is_empty() {
        "压缩包".to_string()
    } else {
        stem
    };
    let parent = match dir {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => p.parent().map(|x| x.to_path_buf()).unwrap_or_default(),
    };
    parent
        .join(format!("{}.{}", stem, ext_of_format(&format)))
        .display()
        .to_string()
}

// ---------------------------------------------------------------------------
// 命令：向压缩包内追加（拖入）
// ---------------------------------------------------------------------------

#[tauri::command]
async fn append_to_archive(path: String, files: Vec<String>) -> Result<ArchiveDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let list: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
        zip3f::extract::append_files_to_zip(Path::new(&path), &list)
            .map_err(|e| e.to_string())?;
        preview_impl(&path)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// 命令：拖出到资源管理器
// ---------------------------------------------------------------------------

fn drag_root_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("3F-ZIP").join("drag")
}

/// 清理上次遗留的拖出临时文件（超过 1 小时的）
fn cleanup_drag_dirs() {
    let root = drag_root_dir();
    let Ok(rd) = std::fs::read_dir(&root) else {
        return;
    };
    let now = SystemTime::now();
    for e in rd.flatten() {
        let p = e.path();
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| d > Duration::from_secs(3600))
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

struct HwndWrap(isize);

impl raw_window_handle::HasWindowHandle for HwndWrap {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let h = std::num::NonZeroIsize::new(self.0)
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let handle = raw_window_handle::Win32WindowHandle::new(h);
        Ok(unsafe {
            raw_window_handle::WindowHandle::borrow_raw(raw_window_handle::RawWindowHandle::Win32(
                handle,
            ))
        })
    }
}

/// 拖出：把包内文件解到临时目录，再用 OLE 拖放交给资源管理器
/// entries：包内文件完整路径列表；root：被拖动节点的包内路径；is_dir：是否为目录节点
#[tauri::command]
async fn drag_out(
    window: tauri::WebviewWindow,
    path: String,
    entries: Vec<String>,
    root: String,
    is_dir: bool,
    password: Option<String>,
) -> Result<(), String> {
    if entries.is_empty() {
        return Err("没有可拖出的文件".into());
    }
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let out_dir = drag_root_dir().join(format!("{}-{}", std::process::id(), stamp));
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("创建临时目录失败: {e}"))?;

    let archive = path.clone();
    let pw = password.clone();
    let root_name = sanitize(&base_name(&root));
    // 目录：保持内部层级，放进 根目录名/ 下；文件：直接放临时目录
    let prefix = format!("{}/", root.trim_end_matches('/'));
    let base_dir = if is_dir {
        let d = out_dir.join(&root_name);
        std::fs::create_dir_all(&d).map_err(|e| format!("创建临时目录失败: {e}"))?;
        d
    } else {
        out_dir.clone()
    };

    for entry in &entries {
        let rel = if is_dir {
            entry
                .strip_prefix(&prefix)
                .map(|s| s.to_string())
                .unwrap_or_else(|| base_name(entry))
        } else {
            base_name(entry)
        };
        let rel = rel.replace('\\', "/");
        let target = base_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let bytes = zip3f::extract::extract_entry_bytes(Path::new(&archive), entry, pw.as_deref())
            .map_err(|e| format!("导出 {entry} 失败: {e}"))?;
        std::fs::write(&target, bytes).map_err(|e| format!("写入临时文件失败: {e}"))?;
    }

    let top = base_dir;
    if !top.exists() {
        return Err("没有可拖出的内容".into());
    }

    let win = window.clone();
    let files_c = vec![top];
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let win2 = win.clone();
    win.run_on_main_thread(move || {
        let hwnd = win2.hwnd().map(|h| h.0 as isize).unwrap_or(0);
        let helper = HwndWrap(hwnd);
        let _ = drag::start_drag(
            &helper,
            drag::DragItem::Files(files_c),
            drag::Image::Raw(include_bytes!("../icons/drag.png").to_vec()),
            |_res, _pos| {},
            drag::Options::default(),
        );
        let _ = tx.send(());
    })
    .map_err(|e| e.to_string())?;

    let _ = tauri::async_runtime::spawn_blocking(move || {
        let _ = rx.recv_timeout(Duration::from_secs(300));
    })
    .await;

    Ok(())
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect()
}

// ---------------------------------------------------------------------------
// 命令：打开位置 / 打开路径
// ---------------------------------------------------------------------------

#[tauri::command]
fn reveal(path: String) {
    reveal_impl(&path);
}

#[tauri::command]
fn open_path(path: String) {
    let mut cmd = std::process::Command::new("explorer");
    cmd.arg(&path);
    let _ = no_window(&mut cmd).spawn();
}

// ---------------------------------------------------------------------------
// 命令：启动参数（右键菜单传入）
// ---------------------------------------------------------------------------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct InitialTask {
    action: String,
    path: String,
    out: Option<String>,
}

#[tauri::command]
fn initial_task() -> Option<InitialTask> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    app_log(&format!("initial_task args: {args:?}"));
    if args.len() < 2 {
        return None;
    }
    let action = args[0].to_lowercase();
    if !matches!(action.as_str(), "extract" | "compress" | "open") {
        return None;
    }
    let mut out = None;
    let mut i = 2;
    while i < args.len() {
        if (args[i] == "-o" || args[i] == "--output") && i + 1 < args.len() {
            out = Some(args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    Some(InitialTask {
        action,
        path: args[1].clone(),
        out,
    })
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

fn main() {
    cleanup_drag_dirs();
    tauri::Builder::default()
        .manage(Tasks::default())
        .invoke_handler(tauri::generate_handler![
            preview,
            path_info,
            extract_file,
            compress_files,
            cancel_task,
            pick_files,
            pick_folder,
            pick_save,
            default_output,
            append_to_archive,
            drag_out,
            reveal,
            open_path,
            initial_task
        ])
        .setup(|app| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_title("3F-ZIP 压缩 / 解压工具");
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("3F-ZIP 启动失败");
}
// frontend asset hash: index-BrBPFem_
