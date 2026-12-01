<script setup lang="ts">
import { computed, ref, shallowRef, useTemplateRef, watch } from 'vue'
import AppIcon from './AppIcon.vue'
import DownloadPanel from './DownloadPanel.vue'
import { useDownloads, type DownloadTask } from '../composables/useDownloads'
import { overlayActive, showOverlay, type DownloadAnchor } from '../lib/overlay'
import { errorText, hideWebSurface } from '../lib/workspace'

const props = defineProps<{ webpage?: boolean }>()
const emit = defineEmits<{ active: [active: boolean] }>()
const button = useTemplateRef<HTMLButtonElement>('button')
const { tasks, refresh } = useDownloads()
const acknowledged = shallowRef(new Map<string, DownloadTask['state']>())
const opening = ref(false)
const nativeOpen = ref(false)
const fallback = ref(false)
const anchor = ref<DownloadAnchor>()
const error = ref('')
const count = computed(() => tasks.value.filter(task => task.state === 'active').length)
const unread = computed(() => tasks.value.some(task => task.state !== 'active' && acknowledged.value.get(task.id) !== task.state))
const label = computed(() => count.value ? `下载，${count.value} 项进行中` : unread.value ? '下载，有新状态' : '下载')

function acknowledge() {
  acknowledged.value = new Map(tasks.value.map(task => [task.id, task.state]))
}

watch(overlayActive, active => { if (!active) nativeOpen.value = false })
watch(tasks, () => { if (nativeOpen.value || fallback.value) acknowledge() })

function close() {
  acknowledge()
  fallback.value = false
  emit('active', false)
  button.value?.focus()
}

async function open() {
  if (opening.value || fallback.value || overlayActive.value || !button.value) return
  button.value.focus()
  const bounds = button.value.getBoundingClientRect()
  anchor.value = {
    top: Math.max(0, Math.round(bounds.bottom + 6)),
    right: Math.max(0, Math.round(window.innerWidth - bounds.right)),
  }
  opening.value = true
  error.value = ''
  try {
    if (await showOverlay({ mode: 'downloads', downloadAnchor: anchor.value })) {
      nativeOpen.value = overlayActive.value
    } else {
      if (props.webpage) {
        emit('active', true)
        await hideWebSurface()
      }
      fallback.value = true
    }
    await refresh()
    acknowledge()
  } catch (cause) {
    emit('active', false)
    error.value = errorText(cause)
  } finally {
    opening.value = false
  }
}
</script>

<template>
  <button
    ref="button"
    class="plain-icon download-button"
    type="button"
    aria-haspopup="dialog"
    :aria-expanded="nativeOpen || fallback"
    :aria-label="label"
    :title="error || label"
    :aria-disabled="opening"
    @click="open"
  >
    <AppIcon name="download" />
    <span v-if="count || unread" class="download-dot" aria-hidden="true"></span>
  </button>
  <span v-if="error" class="sr-only" role="alert">{{ error }}</span>
  <Teleport to="body">
    <DownloadPanel v-if="fallback" :anchor="anchor" @close="close" />
  </Teleport>
</template>

<style scoped>
.download-button { position: relative; }
.download-button[aria-expanded='true'] { color: var(--focus); background: var(--surface); }
.download-dot {
  position: absolute;
  top: 4px;
  right: 4px;
  width: 9px;
  height: 9px;
  border: 2px solid var(--shell);
  border-radius: 50%;
  background: var(--focus);
  pointer-events: none;
}
</style>
