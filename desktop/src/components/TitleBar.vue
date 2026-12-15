<script setup>
import { ref } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'

const win = getCurrentWindow()
const maximized = ref(false)

async function sync() {
  try {
    maximized.value = await win.isMaximized()
  } catch (e) {
    /* ignore */
  }
}

async function minimize() {
  await win.minimize()
}

async function toggleMax() {
  await win.toggleMaximize()
  setTimeout(sync, 60)
}

async function close() {
  await win.close()
}

function onDblClick() {
  toggleMax()
}

sync()
</script>

<template>
  <div class="titlebar" data-tauri-drag-region @dblclick="onDblClick">
    <div class="brand-mark" data-tauri-drag-region>3F</div>
    <div class="brand-name" data-tauri-drag-region>3F-ZIP</div>
    <div class="spacer" data-tauri-drag-region />
    <div class="win-btns">
      <button class="win-btn" title="最小化" @click="minimize">
        <svg width="12" height="12" viewBox="0 0 12 12" stroke="currentColor" stroke-width="1.2">
          <path d="M2.5 6h7" stroke-linecap="round" />
        </svg>
      </button>
      <button class="win-btn" :title="maximized ? '还原' : '最大化'" @click="toggleMax">
        <svg v-if="!maximized" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2">
          <rect x="2.5" y="2.5" width="7" height="7" rx="0.6" />
        </svg>
        <svg v-else width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2">
          <rect x="2.6" y="4.2" width="5.6" height="5.4" rx="0.6" />
          <path d="M4.2 4.2V2.6h5.2v5.2H7.8" />
        </svg>
      </button>
      <button class="win-btn close" title="关闭" @click="close">
        <svg width="12" height="12" viewBox="0 0 12 12" stroke="currentColor" stroke-width="1.2" stroke-linecap="round">
          <path d="M3 3l6 6M9 3l-6 6" />
        </svg>
      </button>
    </div>
  </div>
</template>