<script setup>
// 轻量内联图标（无第三方依赖，避免额外体积）
const props = defineProps({
  name: { type: String, required: true },
  size: { type: [Number, String], default: 16 },
  stroke: { type: [Number, String], default: 1.7 }
})

const PATHS = {
  folder:
    'M3 6.5A2 2 0 0 1 5 4.5h3.6l1.6 2H19a2 2 0 0 1 2 2v8.2a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
  file: 'M6 3.5h6.5L18 9v11a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 6 20z M12.5 3.8V9H18',
  archive:
    'M4 7.5A2.5 2.5 0 0 1 6.5 5h11A2.5 2.5 0 0 1 20 7.5v11A2.5 2.5 0 0 1 17.5 21h-11A2.5 2.5 0 0 1 4 18.5z M9.5 5v2.2 M12 5v2.2 M9.5 9h3 M11 9v2.6h.1 M10 13.2h2 M11 13.2v3.2',
  chevron: 'M9 6l6 6-6 6',
  close: 'M6 6l12 12 M18 6L6 18',
  plus: 'M12 5v14 M5 12h14',
  check: 'M4.5 12.5l5 5 10-10',
  eye: 'M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z M12 14.8a2.8 2.8 0 1 0 0-5.6 2.8 2.8 0 0 0 0 5.6z',
  eyeOff:
    'M3 3l18 18 M10.6 6.2A8.9 8.9 0 0 1 12 6c6 0 9.5 6 9.5 6a17 17 0 0 1-2.4 3.1 M6.3 7.6A16.6 16.6 0 0 0 2.5 12S6 18 12 18c1.2 0 2.3-.2 3.3-.7 M9.9 9.9a3 3 0 0 0 4.2 4.2',
  back: 'M15 5l-7 7 7 7',
  up: 'M12 19V5 M5 12l7-7 7 7',
  minimize: 'M5 12h14',
  maximize: 'M5.5 5.5h13v13h-13z',
  restore: 'M8 8h11v11H8z M5 16V5h11',
  trash: 'M4.5 7h15 M9.5 7V5h5v2 M6.5 7l1 13h9l1-13',
  sliders: 'M4 7h10 M18 7h2 M4 17h4 M12 17h8 M16 4.5v5 M8 14.5v5',
  save: 'M5 5h11l3 3v11H5z M8 5v6h7V5 M8 19v-5h8v5',
  refresh:
    'M20 12a8 8 0 1 1-2.5-5.8 M20 4.5V10h-5.5',
  info: 'M12 3.6a8.4 8.4 0 1 0 0 16.8 8.4 8.4 0 0 0 0-16.8z M12 10.6v5.2 M12 7.6v.2',
  alert: 'M12 3.8l8.6 15H3.4z M12 9.5v4.4 M12 16.6v.2',
  drag: 'M9 7.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z M15 7.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z M9 13a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z M15 13a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z M9 18.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z M15 18.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z',
  open: 'M4 6.5A1.5 1.5 0 0 1 5.5 5h4l1.6 2H19A1.5 1.5 0 0 1 20.5 8.5V10H6.8a2 2 0 0 0-1.9 1.4L4 14.6z M4.2 15.3l1.7-4.4a1 1 0 0 1 .9-.6h14a1 1 0 0 1 .95 1.3l-1.7 5.2a1.5 1.5 0 0 1-1.4 1H5.6a1.5 1.5 0 0 1-1.4-2z'
}

const d = PATHS[props.name] || PATHS.info
</script>

<template>
  <svg
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    fill="none"
    :stroke-width="stroke"
    stroke="currentColor"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path :d="d" />
  </svg>
</template>

<style scoped>
svg {
  display: block;
  flex: 0 0 auto;
}
</style>