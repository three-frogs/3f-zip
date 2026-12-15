<script setup>
import { ref, watch } from 'vue'
import { state, runExtract } from '../store'

const pwd = ref('')
const show = ref(false)

watch(
  () => state.needPassword,
  (v) => {
    if (v) {
      pwd.value = ''
      show.value = false
    }
  }
)

function confirm() {
  if (!pwd.value) return
  state.needPassword = false
  state.extractPassword = pwd.value
  runExtract(pwd.value)
}

function cancel() {
  state.needPassword = false
}
</script>

<template>
  <div class="mask" @click.self="cancel">
    <div class="dialog">
      <h3>需要密码</h3>
      <p>{{ state.error || '压缩包已加密，请输入密码后继续解压' }}</p>
      <div class="input-wrap">
        <input
          v-model="pwd"
          class="input"
          :type="show ? 'text' : 'password'"
          placeholder="输入密码"
          autofocus
          @keyup.enter="confirm"
        />
        <button class="eye" :title="show ? '隐藏' : '显示'" @click="show = !show">
          <svg v-if="!show" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round">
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
      <div class="dialog-actions">
        <button class="btn" @click="cancel">取消</button>
        <button class="btn btn-primary" :disabled="!pwd" @click="confirm">解压</button>
      </div>
    </div>
  </div>
</template>