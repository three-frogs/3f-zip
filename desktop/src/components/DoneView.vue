<script setup>
import { computed } from 'vue'
import { api, humanSize, humanDuration } from '../api'
import { state, go, resetHome, runCompress } from '../store'

const r = computed(() => state.result || {})

function openFolder() {
  if (r.value.output) api.reveal(r.value.output)
}

function again() {
  if (r.value.action === '压缩') {
    runCompress()
  } else {
    go('extract')
  }
}
</script>

<template>
  <div class="done-wrap">
    <div class="done-icon">
      <svg width="30" height="30" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M4.5 12.5l5 5 10-10" />
      </svg>
    </div>
    <h2>{{ r.action }}完成</h2>
    <div class="sub ellipsis" style="max-width: 100%" :title="r.output">{{ r.output }}</div>

    <div class="stat-grid">
      <div class="stat">
        <div class="k">文件数</div>
        <div class="v num">{{ r.files }}</div>
      </div>
      <div class="stat">
        <div class="k">输入大小</div>
        <div class="v num">{{ humanSize(r.bytesIn) }}</div>
      </div>
      <div class="stat">
        <div class="k">输出大小</div>
        <div class="v num">{{ humanSize(r.bytesOut) }}</div>
      </div>
      <div class="stat">
        <div class="k">耗时</div>
        <div class="v num">{{ humanDuration(r.duration) }}</div>
      </div>
    </div>

    <div class="path-box">
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#8b9ab6" stroke-width="1.7" stroke-linejoin="round" style="flex: 0 0 auto">
        <path d="M3 6.5A2 2 0 0 1 5 4.5h3.6l1.6 2H19a2 2 0 0 1 2 2v8.2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
      </svg>
      <span class="p ellipsis" :title="r.output">{{ r.output }}</span>
      <button class="btn btn-sm" @click="openFolder">打开位置</button>
    </div>

    <div class="done-actions">
      <button class="btn" @click="resetHome()">返回主页</button>
      <button class="btn btn-primary" @click="again">再来一次</button>
    </div>
  </div>
</template>