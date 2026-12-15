import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

/** 与 Rust 端命令一一对应 */
export const api = {
  // 压缩包预览（目录树 + 包信息）
  preview: (path) => invoke('preview', { path }),
  // 解压（带进度事件、可取消、可选密码）
  extract: (payload) => invoke('extract_file', payload),
  // 压缩（多源、格式、级别、密码、分卷）
  compress: (payload) => invoke('compress_files', payload),
  // 取消正在进行的任务
  cancel: (id) => invoke('cancel_task', { id }),

  // 文件选择
  pickFiles: () => invoke('pick_files'),
  pickFolder: () => invoke('pick_folder'),
  pickSave: (defaultName, format) => invoke('pick_save', { defaultName, format }),

  // 拖拽
  dragOut: (payload) => invoke('drag_out', payload),
  appendToArchive: (path, files) => invoke('append_to_archive', { path, files }),

  // 杂项
  reveal: (path) => invoke('reveal', { path }),
  openPath: (path) => invoke('open_path', { path }),
  defaultOutput: (input, format, dir) => invoke('default_output', { input, format, dir }),
  initialTask: () => invoke('initial_task'),
  pathInfo: (paths) => invoke('path_info', { paths }),

  // 任务进度事件
  onProgress: (cb) => listen('task-progress', (e) => cb(e.payload))
}

/** 字节数 → [数值, 单位]，用于等宽数字排版 */
export function splitSize(bytes) {
  if (!bytes || bytes < 0) return ['0', 'B']
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let v = bytes
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return [i === 0 ? String(v) : v.toFixed(v >= 100 ? 0 : v >= 10 ? 1 : 2), units[i]]
}

export function humanSize(bytes) {
  const [n, u] = splitSize(bytes)
  return `${n} ${u}`
}

/** 秒 → "1.24s" / "1分12s" */
export function humanDuration(sec) {
  if (sec == null) return '-'
  if (sec < 60) return `${sec.toFixed(2)}s`
  const m = Math.floor(sec / 60)
  const s = Math.round(sec % 60)
  return `${m}分${s}s`
}