<script setup lang="ts">
import { computed, nextTick, onMounted, ref, useTemplateRef, watch } from 'vue'
import AppIcon from './AppIcon.vue'
import { useDialogDismiss } from '../composables/useDialogDismiss'
import { useDownloads, type DownloadTask } from '../composables/useDownloads'
import type { DownloadAnchor } from '../lib/overlay'
import { errorText, hostCommand } from '../lib/workspace'

type Action = 'pause' | 'resume' | 'cancel' | 'openFolder'

const props = defineProps<{ anchor?: DownloadAnchor }>()
const emit = defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement>()
const closeButton = useTemplateRef<HTMLButtonElement>('closeButton')
const { tasks, loading, error, refresh } = useDownloads(true)
const actionError = ref('')
const acting = ref<string>()
const activeCount = computed(() => tasks.value.filter(task => task.state === 'active').length)
const sizeNumber = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 })
const stateIcon = { active: 'download', paused: 'pause', complete: 'check', failed: 'alert', canceled: 'close' } as const

function size(bytes: number) {
  for (const unit of ['B', 'KB', 'MB', 'GB', 'TB']) {
    if (bytes < 1024 || unit === 'TB') return `${sizeNumber.format(bytes)} ${unit}`
    bytes /= 1024
  }
}

function status(task: DownloadTask) {
  switch (task.state) {
    case 'active': return task.totalBytes ? `${size(task.receivedBytes)} / ${size(task.totalBytes)}` : `下载中 · ${size(task.receivedBytes)}`
    case 'paused': return '已暂停'
    case 'complete': return `已完成 · ${size(task.receivedBytes)}`
    case 'failed': return task.error ? `失败 · ${task.error}` : '下载失败'
    case 'canceled': return '已取消'
  }
}

async function perform(task: DownloadTask, action: Action) {
  if (acting.value) return
  acting.value = task.id
  actionError.value = ''
  try {
    await hostCommand('web_download_action', { id: task.id, action })
  } catch (cause) {
    actionError.value = errorText(cause)
  } finally {
    await refresh()
    acting.value = undefined
  }
}

onMounted(() => dialog.value?.showModal())
useDialogDismiss(dialog)

watch(tasks, async () => {
  const focus = document.activeElement
  const row = focus?.closest('.download-task')
  if (!row || !dialog.value?.contains(row)) return
  await nextTick()
  if (!dialog.value?.open || dialog.value.contains(document.activeElement)) return
  const target = row.querySelector<HTMLButtonElement>('button') ?? closeButton.value
  if (target?.isConnected) target.focus()
  else closeButton.value?.focus()
})
</script>

<template>
  <dialog
    ref="dialog"
    class="settings-dialog download-panel"
    :style="{ '--download-top': `${anchor?.top ?? 44}px`, '--download-right': `${anchor?.right ?? 12}px` }"
    aria-labelledby="downloads-title"
    @cancel.prevent="emit('close')"
  >
    <header class="download-header">
      <h2 id="downloads-title">下载</h2>
      <span v-if="activeCount" class="download-count">{{ activeCount }} 项进行中</span>
      <button ref="closeButton" class="plain-icon" type="button" aria-label="关闭下载面板" title="关闭" autofocus @click="emit('close')"><AppIcon name="close" /></button>
    </header>
    <p v-if="actionError || error" class="download-error" role="alert">
      {{ actionError || error }}
      <button v-if="error" class="text-button" type="button" @click="refresh">重新读取</button>
    </p>
    <p v-if="loading" class="download-empty" role="status">正在读取下载任务…</p>
    <p v-else-if="!tasks.length && !error" class="download-empty">暂无下载任务</p>
    <ul v-if="tasks.length" class="download-tasks" aria-label="下载任务">
      <li v-for="task in tasks" :key="task.id" class="download-task" :data-state="task.state">
        <span class="download-state-icon"><AppIcon :name="stateIcon[task.state]" /></span>
        <div class="download-detail">
          <strong class="download-name" :title="task.fileName"><bdi>{{ task.fileName }}</bdi></strong>
          <p class="download-meta"><bdi>{{ task.source }}</bdi><span>·</span><span class="download-status">{{ status(task) }}</span></p>
          <progress
            v-if="task.state === 'active' || task.state === 'paused'"
            :value="task.totalBytes ? Math.min(task.receivedBytes, task.totalBytes) : undefined"
            :max="task.totalBytes || undefined"
            :aria-label="`${task.fileName} 下载进度`"
          />
        </div>
        <div class="download-actions" :aria-busy="acting === task.id">
          <button v-if="task.state === 'active'" class="plain-icon" type="button" :aria-label="`暂停 ${task.fileName}`" title="暂停" :aria-disabled="!!acting" @click="perform(task, 'pause')"><AppIcon name="pause" /></button>
          <button v-if="task.state === 'paused' && task.canResume" class="plain-icon" type="button" :aria-label="`继续 ${task.fileName}`" title="继续" :aria-disabled="!!acting" @click="perform(task, 'resume')"><AppIcon name="play" /></button>
          <button v-if="task.state === 'active' || task.state === 'paused'" class="plain-icon" type="button" :aria-label="`取消 ${task.fileName}`" title="取消" :aria-disabled="!!acting" @click="perform(task, 'cancel')"><AppIcon name="close" /></button>
          <button v-if="task.state === 'failed' && task.canResume" class="text-button" type="button" :aria-label="`重试 ${task.fileName}`" :aria-disabled="!!acting" @click="perform(task, 'resume')">重试</button>
          <button v-if="task.canOpenFolder" class="plain-icon" type="button" :aria-label="`打开 ${task.fileName} 所在文件夹`" title="打开所在文件夹" :aria-disabled="!!acting" @click="perform(task, 'openFolder')"><AppIcon name="folder" /></button>
        </div>
      </li>
    </ul>
  </dialog>
</template>

<style scoped>
.download-panel {
  --panel-width: min(364px, 100vw - 16px);
  --panel-top: clamp(8px, var(--download-top), max(8px, 100dvh - 116px));
  position: fixed;
  inset: var(--panel-top) clamp(8px, var(--download-right), 100vw - var(--panel-width) - 8px) auto auto;
  width: var(--panel-width);
  max-height: min(380px, 100dvh - var(--panel-top) - 8px);
  margin: 0;
  padding: 0;
  overflow: hidden;
  border-radius: 12px;
}
.download-panel[open] { display: flex; flex-direction: column; }
.download-panel::backdrop { background: transparent; }
.download-header { display: flex; flex: none; align-items: center; gap: 8px; padding: 8px 11px 8px 15px; border-bottom: 1px solid var(--line); }
.download-header h2 { flex: 1; min-width: 0; margin: 0; font-size: 15px; font-weight: 650; }
.download-header .plain-icon { width: 30px; height: 30px; }
.download-count, .download-empty { color: var(--text-secondary); font-size: 12px; }
.download-empty { margin: 0; padding: 16px 15px; }
.download-error { margin: 0; padding: 6px 15px; color: #a72e45; font-size: 12px; overflow-wrap: anywhere; }
.download-tasks { min-height: 0; margin: 0; padding: 0 13px; list-style: none; overflow: auto; overscroll-behavior: contain; scrollbar-width: thin; }
.download-task { display: grid; grid-template-columns: 32px minmax(0, 1fr) auto; align-items: start; gap: 9px; padding: 12px 0; }
.download-task + .download-task { border-top: 1px solid var(--line); }
.download-state-icon {
  display: grid; place-items: center; width: 32px; height: 32px; border-radius: 8px;
  color: var(--focus); background: color-mix(in srgb, var(--focus) 13%, transparent);
}
.download-state-icon svg, .download-actions svg { width: 16px; height: 16px; }
.download-task[data-state='complete'] .download-state-icon { color: #327257; background: #e5f2ea; }
.download-task[data-state='failed'] .download-state-icon { color: #a72e45; background: #f9e8ec; }
.download-task[data-state='canceled'] .download-state-icon { color: var(--text-secondary); background: var(--shell); }
.download-detail { min-width: 0; }
.download-name { display: block; color: var(--text-primary); font-size: 13px; line-height: 1.35; overflow-wrap: anywhere; }
.download-meta { display: flex; flex-wrap: wrap; align-items: baseline; gap: 1px 5px; margin: 3px 0 0; color: var(--text-secondary); font-size: 12px; line-height: 1.4; overflow-wrap: anywhere; font-variant-numeric: tabular-nums; }
.download-task[data-state='failed'] .download-status { color: #a72e45; }
.download-actions { display: flex; align-items: center; }
.download-actions .plain-icon { width: 29px; }
.download-actions .text-button { min-height: 32px; padding-inline: 5px; color: var(--focus); }
.download-actions [aria-disabled='true'] { opacity: .55; cursor: default; }
.download-tasks :focus-visible, .download-header :focus-visible { outline-offset: -2px; }
.download-detail progress {
  display: block; width: 100%; height: 4px; margin-top: 7px; border: 0; border-radius: 4px; overflow: hidden;
  accent-color: var(--focus);
}
.download-task[data-state='paused'] progress { opacity: .6; }
[data-theme='dark'] .download-task[data-state='complete'] .download-state-icon { color: #a2d9b5; background: #263e35; }
[data-theme='dark'] .download-task[data-state='failed'] .download-state-icon { color: #ffabb9; background: #4a2936; }
[data-theme='dark'] .download-task[data-state='failed'] .download-status,
[data-theme='dark'] .download-error { color: #ffabb9; }
</style>
