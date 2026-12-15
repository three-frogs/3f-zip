import { reactive, computed } from 'vue'
import { api, humanSize } from './api'

/** 可压缩的格式（7z / rar 仅解压） */
export const COMPRESS_FORMATS = [
  { value: 'zip', label: 'ZIP', desc: '通用、支持密码与分卷' },
  { value: '7z', label: '7Z', desc: '仅解压', disabled: true },
  { value: 'tar', label: 'TAR', desc: '仅打包不压缩' },
  { value: 'tar.gz', label: 'TAR.GZ', desc: 'Linux 常用' },
  { value: 'tar.bz2', label: 'TAR.BZ2', desc: '压缩率较高' },
  { value: 'tar.xz', label: 'TAR.XZ', desc: '压缩率最高' },
  { value: 'tar.zst', label: 'TAR.ZST', desc: '解压速度快' },
  { value: 'gz', label: 'GZ', desc: '单文件压缩' },
  { value: 'bz2', label: 'BZ2', desc: '单文件压缩' },
  { value: 'xz', label: 'XZ', desc: '单文件压缩' },
  { value: 'zst', label: 'ZST', desc: '单文件压缩' }
]

export const SPLIT_OPTIONS = [
  { value: 'none', label: '不分卷' },
  { value: '100', label: '100 MB' },
  { value: '500', label: '500 MB' },
  { value: '1024', label: '1 GB' },
  { value: '2048', label: '2 GB' },
  { value: 'custom', label: '自定义' }
]

export const state = reactive({
  view: 'home', // home | compress | extract | done
  busy: false,
  taskId: '',
  taskKind: '', // 压缩 / 解压
  progress: { stage: '', file: '', filesDone: 0, filesTotal: 0, bytesDone: 0, bytesTotal: 0 },
  speed: 0,
  error: '',
  toast: '',
  dragging: false,

  // 压缩
  items: [], // { path, name, isDir, size }
  format: 'zip',
  level: 'balanced',
  password: '',
  password2: '',
  out: '',
  outTouched: false,
  split: 'none',
  splitInput: '',

  // 解压
  archive: null, // { path, name, format, formatText, size, files, bytes, encrypted, tree }
  expanded: {},
  destMode: 'same', // same | current | custom
  customDest: '',
  extractPassword: '',
  needPassword: false,

  // 结果
  result: null
})

export const totalSize = computed(() =>
  state.items.reduce((s, it) => s + (it.size || 0), 0)
)

export const progressPercent = computed(() => {
  const p = state.progress
  if (p.bytesTotal > 0) return Math.min(100, (p.bytesDone / p.bytesTotal) * 100)
  if (p.filesTotal > 0) return Math.min(100, (p.filesDone / p.filesTotal) * 100)
  return null
})

/** 判断路径是否为可打开的压缩包（保守：看扩展名） */
const ARCHIVE_RE =
  /\.(zip|tar|tar\.gz|tgz|tar\.bz2|tbz2|tbz|tar\.xz|txz|tar\.zst|tzst|tar\.zstd|gz|gzip|bz2|xz|zst|zstd|7z|rar)(\.\d{3})?$/i

export function isArchive(path) {
  return ARCHIVE_RE.test(path)
}

export function baseName(path) {
  const s = String(path).replace(/[\\/]+$/, '')
  const i = Math.max(s.lastIndexOf('\\'), s.lastIndexOf('/'))
  return i >= 0 ? s.slice(i + 1) : s
}

export function stripExt(name) {
  return name.replace(
    /\.(tar\.gz|tar\.bz2|tar\.xz|tar\.zst|tar\.zstd|tgz|tbz2|tbz|txz|tzst|zip|7z|rar|tar|gz|gzip|bz2|xz|zst|zstd)$/i,
    ''
  )
}

/** 分卷大小（MB → 字节）；自定义返回 null 表示无效 */
export function splitBytes() {
  if (state.split === 'none') return null
  if (state.split === 'custom') {
    const raw = state.splitInput.trim()
    const m = raw.match(/^([\d.]+)\s*([kmg]?)b?$/i)
    if (!m) return null
    const n = parseFloat(m[1])
    if (!isFinite(n) || n <= 0) return null
    const mult = { '': 1024 * 1024, k: 1024, m: 1024 * 1024, g: 1024 * 1024 * 1024 }[
      (m[2] || '').toLowerCase()
    ]
    return Math.max(1, Math.round(n * mult))
  }
  return Number(state.split) * 1024 * 1024
}

export function splitLabel() {
  if (state.split === 'none') return ''
  const b = splitBytes()
  return b ? humanSize(b) : ''
}

/* ------------------------- 动作 ------------------------- */

export function toast(msg) {
  state.toast = msg
  clearTimeout(toast._t)
  toast._t = setTimeout(() => (state.toast = ''), 2400)
}

export function go(view) {
  state.view = view
  state.error = ''
}

export function resetHome() {
  state.items = []
  state.format = 'zip'
  state.level = 'balanced'
  state.password = ''
  state.password2 = ''
  state.out = ''
  state.outTouched = false
  state.split = 'none'
  state.splitInput = ''
  state.archive = null
  state.expanded = {}
  state.destMode = 'same'
  state.customDest = ''
  state.extractPassword = ''
  state.needPassword = false
  state.result = null
  state.error = ''
  go('home')
}

/** 把一组路径分派到合适视图：单个压缩包 → 解压预览；其余 → 压缩页 */
export async function routePaths(paths) {
  if (!paths || !paths.length) return
  const infos = await api.pathInfo(paths)
  const archives = infos.filter((i) => i.archive)
  if (archives.length === 1 && infos.length === 1) {
    await openArchive(archives[0].path)
    return
  }
  addToCompress(infos)
  go('compress')
}

export function addToCompress(infos) {
  for (const it of infos) {
    if (state.items.some((x) => x.path === it.path)) continue
    state.items.push({ path: it.path, name: it.name, isDir: it.isDir, size: it.size })
  }
  if (!state.outTouched) refreshDefaultOut()
}

export async function refreshDefaultOut() {
  if (!state.items.length) {
    state.out = ''
    return
  }
  try {
    state.out = await api.defaultOutput(state.items[0].path, state.format, null)
  } catch (e) {
    state.out = ''
  }
}

export async function openArchive(path) {
  state.error = ''
  state.busy = true
  state.taskKind = '读取'
  state.progress = { stage: '正在读取压缩包内容', file: baseName(path), filesDone: 0, filesTotal: 0, bytesDone: 0, bytesTotal: 0 }
  try {
    const info = await api.preview(path)
    state.archive = info
    state.expanded = {}
    // 默认展开第一层目录
    for (const n of info.tree) if (n.dir) state.expanded[n.path] = true
    state.destMode = 'same'
    state.customDest = ''
    state.extractPassword = ''
    state.needPassword = false
    go('extract')
  } catch (e) {
    state.error = String(e)
    toast('无法读取压缩包')
  } finally {
    state.busy = false
    state.taskKind = ''
  }
}

/** 解压执行（密码错误时保留在本页并可重试） */
export async function runExtract(password) {
  if (state.busy) return
  const pwd = password !== undefined ? password : state.extractPassword
  const id = `t${Date.now()}`
  state.taskId = id
  state.taskKind = '解压'
  state.busy = true
  state.error = ''
  state.progress = { stage: '准备中', file: '', filesDone: 0, filesTotal: 0, bytesDone: 0, bytesTotal: 0 }
  state.speed = 0
  try {
    const r = await api.extract({
      id,
      path: state.archive.path,
      dest: state.customDest && state.destMode === 'custom' ? state.customDest : null,
      destMode: state.destMode,
      password: pwd ? pwd : null
    })
    state.result = r
    state.needPassword = false
    go('done')
  } catch (e) {
    const msg = String(e)
    state.error = msg
    if (msg.includes('密码错误') || msg.includes('需要密码')) {
      state.needPassword = true
      state.extractPassword = ''
    }
  } finally {
    state.busy = false
    state.taskKind = ''
    state.taskId = ''
  }
}

export async function runCompress() {
  if (state.busy) return
  if (!state.items.length) {
    toast('请先添加要压缩的文件')
    return
  }
  if (state.split === 'custom' && !splitBytes()) {
    toast('分卷大小格式无效，例如 100M / 2G')
    return
  }
  const id = `t${Date.now()}`
  state.taskId = id
  state.taskKind = '压缩'
  state.busy = true
  state.error = ''
  state.progress = { stage: '准备中', file: '', filesDone: 0, filesTotal: 0, bytesDone: 0, bytesTotal: 0 }
  state.speed = 0
  try {
    const r = await api.compress({
      id,
      inputs: state.items.map((i) => i.path),
      output: state.out || null,
      format: state.format,
      level: state.level,
      password: state.password || null,
      split: splitBytes()
    })
    state.result = r
    go('done')
  } catch (e) {
    state.error = String(e)
    toast('压缩失败')
  } finally {
    state.busy = false
    state.taskKind = ''
    state.taskId = ''
  }
}

export async function cancelTask() {
  if (!state.taskId) return
  try {
    await api.cancel(state.taskId)
  } catch (e) {
    /* ignore */
  }
}