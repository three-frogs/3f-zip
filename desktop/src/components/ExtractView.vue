<script setup>
import { computed, onMounted, onUnmounted } from 'vue'
import { api, humanSize, splitSize } from '../api'
import { state, go, openArchive, runExtract, toast, baseName } from '../store'

const archive = computed(() => state.archive)

const rows = computed(() => {
  const out = []
  const walk = (nodes, depth) => {
    for (const n of nodes) {
      out.push({ ...n, depth })
      if (n.dir && state.expanded[n.path]) walk(n.children, depth + 1)
    }
  }
  if (archive.value) walk(archive.value.tree, 0)
  return out
})

const allExpanded = computed(() => {
  if (!archive.value) return false
  const dirs = []
  const walk = (nodes) => {
    for (const n of nodes) {
      if (n.dir) {
        dirs.push(n.path)
        walk(n.children)
      }
    }
  }
  walk(archive.value.tree)
  return dirs.length > 0 && dirs.every((p) => state.expanded[p])
})

function toggle(node) {
  if (!node.dir) return
  if (state.expanded[node.path]) delete state.expanded[node.path]
  else state.expanded[node.path] = true
}

function toggleAll() {
  if (allExpanded.value) {
    state.expanded = {}
  } else {
    const walk = (nodes) => {
      for (const n of nodes) {
        if (n.dir) {
          state.expanded[n.path] = true
          walk(n.children)
        }
      }
    }
    walk(archive.value.tree)
  }
}

/** 收集某目录下的全部文件（拖出目录时用） */
function collectFiles(node) {
  const out = []
  const walk = (list) => {
    for (const n of list) {
      if (n.dir) walk(n.children)
      else out.push(n.path)
    }
  }
  walk(node.children || [])
  return out
}

/* ---------------- 拖出到资源管理器 ---------------- */
let pending = null

function onRowDown(e, row) {
  if (e.button !== 0) return
  if (row.dir && row.files === 0) return
  pending = { x: e.clientX, y: e.clientY, row }
}

function onGlobalMove(e) {
  if (!pending) return
  const dx = e.clientX - pending.x
  const dy = e.clientY - pending.y
  if (dx * dx + dy * dy < 49) return
  const row = pending.row
  pending = null
  startDragOut(row)
}

function onGlobalUp() {
  pending = null
}

async function startDragOut(row) {
  const entries = row.dir ? collectFiles(row) : [row.path]
  if (!entries.length) {
    toast('该文件夹为空')
    return
  }
  try {
    await api.dragOut({
      path: state.archive.path,
      entries,
      root: row.path,
      isDir: row.dir,
      password: state.extractPassword || null
    })
  } catch (e) {
    toast(String(e))
  }
}

onMounted(() => {
  window.addEventListener('mousemove', onGlobalMove)
  window.addEventListener('mouseup', onGlobalUp)
})
onUnmounted(() => {
  window.removeEventListener('mousemove', onGlobalMove)
  window.removeEventListener('mouseup', onGlobalUp)
})

/* ---------------- 解压位置 ---------------- */
async function browseDest() {
  const p = await api.pickFolder()
  if (p) {
    state.customDest = p
    state.destMode = 'custom'
  }
}

const destHint = computed(() => {
  if (!archive.value) return ''
  const parent = archive.value.path.replace(/[\\/][^\\/]+$/, '')
  const sep = archive.value.path.includes('\\') ? '\\' : '/'
  if (state.destMode === 'current') return parent
  if (state.destMode === 'custom') return state.customDest || '请选择目录'
  let name = baseName(archive.value.path).replace(/\.\d{3}$/, '')
  name = name.replace(
    /\.(tar\.gz|tar\.bz2|tar\.xz|tar\.zst|tar\.zstd|tgz|tbz2|tbz|txz|tzst|zip|7z|rar|tar|gz|gzip|bz2|xz|zst|zstd)$/i,
    ''
  )
  return `${parent}${sep}${name || 'extracted'}`
})

function start() {
  const pwd = state.extractPassword || ''
  // 加密包且还没输入密码：先弹密码框，不发起注定失败的解压
  if (archive.value?.encrypted && !pwd) {
    state.error = ''
    state.needPassword = true
    return
  }
  runExtract(pwd)
}
</script>

<template>
  <div v-if="archive">
    <div class="page-head">
      <button class="back-btn" title="返回" @click="go('home')">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
          <path d="M15 5l-7 7 7 7" />
        </svg>
      </button>
      <div style="flex: 1; min-width: 0">
        <h1 class="page-title ellipsis" :title="archive.path">{{ archive.name }}</h1>
        <div class="meta-chips">
          <span class="chip">{{ archive.format }}</span>
          <span class="chip num">{{ humanSize(archive.size) }}</span>
          <span class="chip num">{{ archive.files }} 个文件</span>
          <span class="chip num" :title="'解压后大小'">{{ humanSize(archive.bytes) }}</span>
          <span v-if="archive.encrypted" class="chip" style="color: #dd8a10; border-color: #f7e3c0; background: #fffaf0">
            已加密
          </span>
          <span v-else class="chip ok">未加密</span>
        </div>
      </div>
      <button class="btn btn-sm" title="重新读取" @click="openArchive(archive.path)">刷新</button>
    </div>

    <div class="card tree-card" style="margin-top: 10px">
      <div class="tree-toolbar">
        <button class="btn btn-sm btn-ghost" @click="toggleAll">
          {{ allExpanded ? '全部折叠' : '全部展开' }}
        </button>
        <div class="grow" />
        <span style="display: inline-flex; align-items: center; gap: 5px">
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round">
            <path d="M9 7.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM15 7.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM9 13a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM15 13a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM9 18.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM15 18.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z" />
          </svg>
          按住文件拖到资源管理器即可直接导出
        </span>
      </div>
      <div class="tree-cols">
        <span class="c-name">名称</span>
        <span class="c-size">大小</span>
      </div>
      <div class="tree-body">
        <div
          v-for="row in rows"
          :key="row.path"
          class="tree-row"
          :class="{ dir: row.dir, file: !row.dir }"
          @mousedown="onRowDown($event, row)"
          @dblclick="row.dir && toggle(row)"
        >
          <span :style="{ width: 14 + row.depth * 16 + 'px', flex: '0 0 auto' }" />
          <button class="twisty" :class="{ open: state.expanded[row.path], empty: !row.dir }" @click.stop="toggle(row)">
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
              <path d="M9 6l6 6-6 6" />
            </svg>
          </button>
          <span class="t-icon">
            <svg v-if="row.dir" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round">
              <path d="M3 6.5A2 2 0 0 1 5 4.5h3.6l1.6 2H19a2 2 0 0 1 2 2v8.2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
            </svg>
            <svg v-else width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round">
              <path d="M6 3.5h6.5L18 9v11a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 6 20z" />
              <path d="M12.5 3.8V9H18" />
            </svg>
          </span>
          <span class="t-name ellipsis" :title="row.name">{{ row.name }}</span>
          <span v-if="!row.dir" class="drag-hint">拖出</span>
          <span class="t-size num">
            <template v-if="row.dir">
              <span class="files">{{ row.files }} 个文件</span>
              <span>{{ humanSize(row.size) }}</span>
            </template>
            <template v-else>{{ humanSize(row.size) }}</template>
          </span>
        </div>
        <div v-if="!rows.length" class="empty-tip">压缩包是空的</div>
      </div>
    </div>

    <!-- 解压选项 -->
    <div class="card card-pad" style="margin-top: 12px">
      <div class="dest-row">
        <span class="field-label" style="width: 56px">解压到</span>
        <label class="radio">
          <input type="radio" value="same" v-model="state.destMode" />
          <span class="dot" />
          <span>同名文件夹</span>
        </label>
        <label class="radio">
          <input type="radio" value="current" v-model="state.destMode" />
          <span class="dot" />
          <span>压缩包所在目录</span>
        </label>
        <label class="radio">
          <input type="radio" value="custom" v-model="state.destMode" />
          <span class="dot" />
          <span>自定义</span>
        </label>
        <button class="btn btn-sm" style="margin-left: 2px" @click="browseDest">选择目录…</button>
      </div>
      <div class="hint ellipsis" style="margin-top: 6px" :title="destHint">目标：{{ destHint }}</div>

      <div v-if="archive.encrypted" style="display: flex; align-items: center; gap: 10px; margin-top: 10px">
        <span class="field-label" style="width: 56px">密码</span>
        <input
          v-model="state.extractPassword"
          class="input"
          type="password"
          style="max-width: 240px"
          placeholder="输入压缩包密码"
          autocomplete="off"
          @keyup.enter="start"
        />
        <span class="hint">该压缩包已加密，需要密码才能解压</span>
      </div>

      <div v-if="state.error" class="err-text">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" style="margin-top: 1px">
          <path d="M12 3.8l8.6 15H3.4z" />
          <path d="M12 9.5v4.4M12 16.6v.2" />
        </svg>
        <span>{{ state.error }}</span>
      </div>
    </div>

    <div class="footer-bar">
      <div class="grow" />
      <button class="btn btn-primary btn-lg" :disabled="state.busy" @click="start">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <path d="M12 4v12" />
          <path d="M7 11l5 5 5-5" />
          <path d="M4 20h16" />
        </svg>
        开始解压
      </button>
    </div>
  </div>
</template>