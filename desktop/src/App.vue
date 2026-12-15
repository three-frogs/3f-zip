<script setup>
import { onMounted, onUnmounted, ref, computed } from 'vue'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { api } from './api'
import {
  state,
  go,
  routePaths,
  addToCompress,
  openArchive,
  toast
} from './store'

import TitleBar from './components/TitleBar.vue'
import HomeView from './components/HomeView.vue'
import CompressView from './components/CompressView.vue'
import ExtractView from './components/ExtractView.vue'
import DoneView from './components/DoneView.vue'
import ProgressCard from './components/ProgressCard.vue'
import PasswordDialog from './components/PasswordDialog.vue'

const viewComp = computed(
  () =>
    ({
      home: HomeView,
      compress: CompressView,
      extract: ExtractView,
      done: DoneView
    })[state.view] || HomeView
)

let unlistenDrop = null
let unlistenProgress = null
let speedTimer = null
let lastSample = { t: 0, bytes: 0 }

onMounted(async () => {
  // 拖入文件：进入/离开时显示蒙层，松手后按当前视图分派
  try {
    unlistenDrop = await getCurrentWebview().onDragDropEvent(async (event) => {
      const p = event.payload
      if (p.type === 'enter' || p.type === 'over') {
        state.dragging = true
      } else if (p.type === 'drop') {
        state.dragging = false
        await handleDrop(p.paths || [])
      } else {
        state.dragging = false
      }
    })
  } catch (e) {
    /* 忽略：例如在浏览器预览环境 */
  }

  // 任务进度
  unlistenProgress = await api.onProgress((p) => {
    if (!state.taskId || p.id !== state.taskId) return
    state.progress = {
      stage: p.stage,
      file: p.file,
      filesDone: p.filesDone,
      filesTotal: p.filesTotal,
      bytesDone: p.bytesDone,
      bytesTotal: p.bytesTotal
    }
  })

  speedTimer = setInterval(() => {
    const b = state.progress.bytesDone
    const now = performance.now()
    if (lastSample.t && b >= lastSample.bytes) {
      const dt = (now - lastSample.t) / 1000
      if (dt > 0.2) {
        state.speed = (b - lastSample.bytes) / dt
      }
    }
    lastSample = { t: now, bytes: b }
  }, 400)

  // 右键菜单启动参数
  try {
    const task = await api.initialTask()
    if (task) {
      if (task.action === 'open' || task.action === 'extract') {
        await openArchive(task.path)
      } else if (task.action === 'compress') {
        const infos = await api.pathInfo([task.path])
        // 命令行/右键菜单带 -o 时沿用指定输出（先占位，避免被默认输出刷新覆盖）
        if (task.out) {
          state.outTouched = true
          state.out = task.out
          addToCompress(infos)
          state.out = task.out
        } else {
          addToCompress(infos)
        }
        go('compress')
      }
    }
  } catch (e) {
    /* ignore */
  }
})

onUnmounted(() => {
  if (unlistenDrop) unlistenDrop()
  if (unlistenProgress) unlistenProgress()
  if (speedTimer) clearInterval(speedTimer)
})

async function handleDrop(paths) {
  if (!paths.length) return
  // 已在解压预览页：拖入 = 往当前 zip 包内追加
  if (state.view === 'extract' && state.archive) {
    if (state.archive.format !== 'ZIP') {
      toast('只有 ZIP 支持拖入添加文件')
      return
    }
    await appendFiles(paths)
    return
  }
  await routePaths(paths)
}

async function appendFiles(paths) {
  try {
    state.busy = true
    state.taskKind = '追加'
    const info = await api.appendToArchive(state.archive.path, paths)
    state.archive = info
    toast(`已添加 ${paths.length} 项到压缩包`)
  } catch (e) {
    toast(String(e))
  } finally {
    state.busy = false
    state.taskKind = ''
  }
}
</script>

<template>
  <div class="app">
    <TitleBar />

    <div class="window-body">
      <div class="page">
        <div class="page-inner">
          <component :is="viewComp" />
        </div>
      </div>

      <ProgressCard v-if="state.busy" />
      <PasswordDialog v-if="state.needPassword" />

      <div v-if="state.error && state.view === 'home'" class="err-banner">
        {{ state.error }}
      </div>

      <transition name="fade">
        <div v-if="state.dragging" class="drop-overlay">
          <div class="inner">
            <svg width="34" height="34" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
              <path d="M12 16V4" />
              <path d="M7 9l5-5 5 5" />
              <path d="M4 15v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3" />
            </svg>
            <div>{{ state.view === 'extract' ? '松开以添加到压缩包' : '松开以添加文件' }}</div>
            <div class="sub">
              {{ state.view === 'extract' ? '文件将追加进当前压缩包' : '自动识别：压缩包 → 解压预览，其他 → 新建压缩' }}
            </div>
          </div>
        </div>
      </transition>

      <transition name="fade">
        <div
          v-if="state.toast"
          style="
            position: absolute;
            left: 50%;
            bottom: 18px;
            transform: translateX(-50%);
            background: #15203c;
            color: #fff;
            padding: 8px 14px;
            border-radius: 10px;
            font-size: 12.5px;
            z-index: 80;
            box-shadow: 0 10px 24px -12px rgba(0, 0, 0, 0.6);
            max-width: 80%;
          "
        >
          {{ state.toast }}
        </div>
      </transition>
    </div>
  </div>
</template>