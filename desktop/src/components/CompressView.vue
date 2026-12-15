<script setup>
import { computed, ref, watch } from 'vue'
import { api, humanSize } from '../api'
import {
  state,
  go,
  resetHome,
  runCompress,
  refreshDefaultOut,
  totalSize,
  splitBytes,
  COMPRESS_FORMATS,
  SPLIT_OPTIONS,
  toast
} from '../store'

const LEVELS = [
  { value: 'fast', label: '更快' },
  { value: 'balanced', label: '均衡' },
  { value: 'small', label: '更小' }
]

const isZip = computed(() => state.format === 'zip')
const isSingleFile = computed(() => ['gz', 'bz2', 'xz', 'zst'].includes(state.format))
const totalFiles = computed(() => state.items.length)

/** 密码：可见性开关 + 二次确认 */
const showPwd = ref(false)
const pwdMismatch = computed(() => !!state.password && state.password2 !== state.password)

/** 提交前的前端校验：密码只对 ZIP 有效，且必须两次一致 */
function submit() {
  if (state.password) {
    if (!isZip.value) {
      toast('密码仅 ZIP 格式支持，当前格式请清空密码')
      return
    }
    if (!state.password2) {
      toast('请再输入一次密码确认')
      return
    }
    if (pwdMismatch.value) {
      toast('两次输入的密码不一致')
      return
    }
  }
  runCompress()
}

function removeItem(i) {
  state.items.splice(i, 1)
  if (!state.items.length) {
    state.out = ''
  } else if (!state.outTouched) {
    refreshDefaultOut()
  }
}

function clearAll() {
  state.items = []
  state.out = ''
  state.outTouched = false
}

async function onFormatChange() {
  if (isSingleFile.value && state.items.length > 1) {
    toast('该格式只能压缩单个文件')
  }
  // 密码与分卷只对 ZIP 有效，切换到其他格式时清掉，避免提交后才报错
  if (!isZip.value) {
    state.password = ''
    state.password2 = ''
    if (state.split !== 'none') toggleSplit('none')
  }
  state.outTouched = false
  await refreshDefaultOut()
}

async function browseOutput() {
  const def = state.out ? state.out.split(/[\\/]/).pop() : `压缩包.${state.format}`
  const picked = await api.pickSave(def, state.format)
  if (picked) {
    state.out = picked
    state.outTouched = true
  }
}

function toggleSplit(v) {
  state.split = v
  if (v !== 'custom') state.splitInput = ''
}

const previewDefault = computed(() => (state.items.length ? state.items[0].name : ''))

watch(
  () => state.items.length,
  (n) => {
    if (n === 0) state.out = ''
  }
)
</script>

<template>
  <div>
    <div class="page-head">
      <button class="back-btn" title="返回" @click="resetHome()">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
          <path d="M15 5l-7 7 7 7" />
        </svg>
      </button>
      <div style="flex: 1; min-width: 0">
        <h1 class="page-title">新建压缩</h1>
        <div class="page-sub">
          <span class="num">{{ totalFiles }}</span> 个项目 · <span class="num">{{ humanSize(totalSize) }}</span>
          <span v-if="state.items.length"> · 继续拖入文件可直接追加</span>
        </div>
      </div>
      <button v-if="state.items.length" class="btn btn-sm btn-ghost" @click="clearAll">清空</button>
    </div>

    <!-- 项目列表 -->
    <div class="card list-card">
      <div class="list-head">
        <span style="flex: 1">待压缩内容</span>
        <span style="width: 90px; text-align: right">大小</span>
        <span style="width: 24px" />
      </div>
      <div v-if="!state.items.length" class="empty-tip">
        还没有项目，拖入文件 / 文件夹或点击「添加文件」
      </div>
      <div v-else class="list-body">
        <div v-for="(it, i) in state.items" :key="it.path" class="list-row">
          <span :style="{ color: it.isDir ? '#e3a53a' : '#7d90b4', display: 'flex' }">
            <svg v-if="it.isDir" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round">
              <path d="M3 6.5A2 2 0 0 1 5 4.5h3.6l1.6 2H19a2 2 0 0 1 2 2v8.2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
            </svg>
            <svg v-else width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round">
              <path d="M6 3.5h6.5L18 9v11a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 6 20z" />
              <path d="M12.5 3.8V9H18" />
            </svg>
          </span>
          <span class="name ellipsis" :title="it.path">{{ it.name }}</span>
          <span class="size num">{{ humanSize(it.size) }}</span>
          <button class="icon-btn" title="移除" @click="removeItem(i)">
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
              <path d="M6 6l12 12M18 6L6 18" />
            </svg>
          </button>
        </div>
      </div>
    </div>

    <!-- 设置 -->
    <div class="card settings" style="margin-top: 12px">
      <div class="setting-row">
        <div class="setting-item">
          <span class="field-label">压缩格式</span>
          <select v-model="state.format" class="input" style="max-width: 190px" @change="onFormatChange">
            <option
              v-for="f in COMPRESS_FORMATS"
              :key="f.value"
              :value="f.value"
              :disabled="f.disabled"
            >
              {{ f.label }} — {{ f.desc }}
            </option>
          </select>
        </div>
        <div class="setting-item">
          <span class="field-label">压缩级别</span>
          <div class="seg">
            <button
              v-for="l in LEVELS"
              :key="l.value"
              :class="{ on: state.level === l.value }"
              @click="state.level = l.value"
            >
              {{ l.label }}
            </button>
          </div>
        </div>
      </div>

      <div class="setting-row">
        <div class="setting-item" style="flex: 1 1 100%">
          <span class="field-label">设置密码</span>
          <div style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap">
            <div class="input-wrap" style="width: 150px; flex: 0 0 150px">
              <input
                v-model="state.password"
                class="input"
                :type="showPwd ? 'text' : 'password'"
                :disabled="!isZip"
                :placeholder="isZip ? '留空则不加密' : '仅 ZIP 支持密码'"
                autocomplete="new-password"
              />
              <button class="eye" :title="showPwd ? '隐藏' : '显示'" @click="showPwd = !showPwd">
                <svg v-if="!showPwd" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round">
                  <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
                  <circle cx="12" cy="12" r="2.8" />
                </svg>
                <svg v-else width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round">
                  <path d="M3 3l18 18" />
                  <path d="M10.6 6.2A8.9 8.9 0 0 1 12 6c6 0 9.5 6 9.5 6a17 17 0 0 1-2.4 3.1" />
                  <path d="M6.3 7.6A16.6 16.6 0 0 0 2.5 12S6 18 12 18c1.2 0 2.3-.2 3.3-.7" />
                  <path d="M9.9 9.9a3 3 0 0 0 4.2 4.2" />
                </svg>
              </button>
            </div>
            <input
              v-if="isZip && state.password"
              v-model="state.password2"
              class="input"
              :type="showPwd ? 'text' : 'password'"
              style="width: 150px; flex: 0 0 150px"
              placeholder="再输入一次确认"
              autocomplete="new-password"
            />
            <span class="hint" :style="{ color: pwdMismatch ? '#e2453e' : state.password ? '#12a35b' : '' }">
              {{ !isZip ? '仅 ZIP' : pwdMismatch ? '两次不一致' : state.password ? '已设置 · AES-256' : '未设置' }}
            </span>
          </div>
        </div>
      </div>

      <div class="setting-row">
        <div class="setting-item grow" style="flex: 1 1 100%">
          <span class="field-label">保存到</span>
          <input v-model="state.out" class="input" :placeholder="previewDefault ? '默认与源文件同目录' : ''" @input="state.outTouched = true" />
          <button class="btn btn-sm" @click="browseOutput">浏览…</button>
        </div>
      </div>

      <div class="setting-row">
        <div class="setting-item" style="flex: 1 1 100%">
          <span class="field-label">分卷大小</span>
          <div class="seg">
            <button
              v-for="s in SPLIT_OPTIONS"
              :key="s.value"
              :class="{ on: state.split === s.value }"
              :disabled="!isZip"
              @click="isZip && toggleSplit(s.value)"
            >
              {{ s.label }}
            </button>
          </div>
          <input
            v-if="state.split === 'custom'"
            v-model="state.splitInput"
            class="input num"
            style="max-width: 110px"
            placeholder="100M / 2G"
          />
          <span v-if="state.split !== 'none' && splitBytes()" class="hint num">
            ≈ 每卷 {{ humanSize(splitBytes()) }}
          </span>
        </div>
      </div>
      <div class="tip-line">
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
          <circle cx="12" cy="12" r="8.4" />
          <path d="M12 10.6v5.2M12 7.6v.2" />
        </svg>
        {{ isZip ? '分卷按固定大小切成 名称.zip.001/.002…，解压时自动合并' : '分卷、密码仅 ZIP 格式支持；7Z / RAR 仅支持解压' }}
      </div>
    </div>

    <div class="footer-bar">
      <div class="grow hint ellipsis">
        <span v-if="state.error" style="color: #e2453e">{{ state.error }}</span>
        <span v-else-if="state.out">输出：{{ state.out }}</span>
      </div>
      <button
        class="btn btn-primary btn-lg"
        :disabled="!state.items.length || state.busy || pwdMismatch"
        @click="submit"
      >
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <path d="M4 7.5A2.5 2.5 0 0 1 6.5 5h11A2.5 2.5 0 0 1 20 7.5v11A2.5 2.5 0 0 1 17.5 21h-11A2.5 2.5 0 0 1 4 18.5z" />
          <path d="M11 5v2.4M13 5v2.4M10.6 9h2.8M12 9v2.6" />
        </svg>
        开始压缩
      </button>
    </div>
  </div>
</template>