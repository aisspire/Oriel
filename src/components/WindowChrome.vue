<script setup lang="ts">
import WindowControls from './WindowControls.vue'
import DownloadButton from './DownloadButton.vue'
import { getDesktopWindow } from '../lib/desktop'

defineProps<{ downloads?: boolean; webpage: boolean }>()
const emit = defineEmits<{ downloadsActive: [active: boolean] }>()
const desktopWindow = getDesktopWindow()
</script>

<template>
  <header v-if="desktopWindow" class="window-chrome">
    <div v-if="!webpage" class="window-drag-region" data-tauri-drag-region></div>
    <DownloadButton v-if="downloads" :webpage="webpage" @active="emit('downloadsActive', $event)" />
    <WindowControls />
  </header>
</template>
