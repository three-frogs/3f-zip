<script setup>
import { computed } from 'vue'
import { humanSize } from '../api'
import { state, progressPercent, cancelTask } from '../store'

const pct = computed(() => progressPercent.value)

const fileLine = computed(() => {
  const p = state.progress
  if (p.file) return p.file
  if (p.filesTotal > 0) return `${p.filesDone} / ${p.filesTotal} 个文件`
  return ''
})

const sizeLine = computed(() => {
  const p = state.progress
  if (!p.bytesTotal) return ''
  return `${humanSize(p.bytesDone)} / ${humanSize(p.bytesTotal)}`
})

const speedLine = computed(() => {
  if (!state.speed || state.speed < 1) return ''
  return `${humanSize(state.speed)}/s`
})
</script>

<template>
  <div class="progress-card">
    <div class="progress-top">
      <span class="stage">{{ state.taskKind }}{{ state.progress.stage ? ' · ' + state.progress.stage : '' }}</span>
      <span class="pct" v-if="pct !== null">{{ pct.toFixed(1) }}%</span>
      <span class="pct" v-else style="color: #8b9ab6">处理中…</span>
    </div>
    <div class="progress-file ellipsis" :title="fileLine">{{ fileLine }}</div>
    <div class="bar" :class="{ indet: pct === null }">
      <i :style="{ width: (pct || 0) + '%' }" />
    </div>
    <div class="progress-foot">
      <span class="num">{{ sizeLine }}</span>
      <span class="num">{{ speedLine }}</span>
      <div class="grow" />
      <button class="btn btn-sm" @click="cancelTask">取消</button>
    </div>
  </div>
</template>