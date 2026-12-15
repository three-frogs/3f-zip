<script setup>
import { api } from '../api'
import { state, go, routePaths, addToCompress, toast } from '../store'

async function chooseFiles() {
  const files = await api.pickFiles()
  if (!files.length) return
  await routePaths(files)
}

async function chooseFolder() {
  const folder = await api.pickFolder()
  if (!folder) return
  const infos = await api.pathInfo([folder])
  addToCompress(infos)
  go('compress')
}

async function newCompress() {
  state.items = []
  go('compress')
}

const FORMATS = ['ZIP', 'TAR', 'TAR.GZ', 'TAR.BZ2', 'TAR.XZ', 'TAR.ZST', 'GZ', 'BZ2', 'XZ', 'ZST', '7Z', 'RAR']
</script>

<template>
  <div class="hero">
    <div class="hero-mark">3F</div>
    <h1>3F-ZIP</h1>
    <p>压缩、解压、预览，一个窗口搞定</p>

    <div class="dropzone" @click="chooseFiles">
      <div class="dz-icon">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
          <path d="M12 16V4" />
          <path d="M7 9l5-5 5 5" />
          <path d="M4 15v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3" />
        </svg>
      </div>
      <div class="dz-main">把文件拖到这里</div>
      <div class="dz-sub">自动识别：压缩包 → 查看内容并解压；其他文件 → 新建压缩</div>
    </div>

    <div class="hero-actions">
      <button class="btn" @click="chooseFiles">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
          <path d="M6 3.5h6.5L18 9v11a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 6 20z" />
        </svg>
        选择文件
      </button>
      <button class="btn" @click="chooseFolder">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
          <path d="M3 6.5A2 2 0 0 1 5 4.5h3.6l1.6 2H19a2 2 0 0 1 2 2v8.2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
        </svg>
        选择文件夹
      </button>
      <button class="btn btn-primary" @click="newCompress">新建压缩</button>
    </div>

    <div class="fmt-chips">
      <span v-for="f in FORMATS" :key="f" class="chip">{{ f }}</span>
    </div>
    <div style="margin-top: 8px" class="hint">支持分卷压缩（zip.001）与加密 zip，加密包支持密码重试</div>
  </div>
</template>