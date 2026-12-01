import { onMounted, onUnmounted, ref } from 'vue'
import { getDesktopApi } from '../lib/desktop'
import { errorText, hostCommand } from '../lib/workspace'

export interface DownloadTask {
  id: string
  entryId: string
  source: string
  fileName: string
  state: 'active' | 'paused' | 'complete' | 'failed' | 'canceled'
  receivedBytes: number
  totalBytes: number | null
  canResume: boolean
  canOpenFolder: boolean
  error: string | null
}

export function useDownloads(trackProgress = false) {
  const tasks = ref<DownloadTask[]>([])
  const loading = ref(true)
  const error = ref('')
  let alive = false
  let dirty = false
  let pending: Promise<void> | undefined
  let timer: ReturnType<typeof setInterval> | undefined
  let unlisten: (() => void) | undefined

  function refresh() {
    if (!alive) return
    dirty = true
    pending ??= read().finally(() => {
      pending = undefined
      if (dirty) void refresh()
    })
    return pending
  }

  async function read() {
    while (alive && dirty) {
      dirty = false
      try {
        const snapshot = await hostCommand<DownloadTask[]>('web_downloads')
        if (alive) { tasks.value = snapshot; error.value = '' }
      } catch (cause) {
        if (alive) error.value = errorText(cause)
      } finally {
        if (alive) loading.value = false
      }
    }
  }

  onMounted(() => {
    alive = true
    void refresh()
    void getDesktopApi()?.event.listen('web-downloads-changed', () => { void refresh() }).then(dispose => {
      if (!alive) { dispose(); return }
      unlisten = dispose
      void refresh()
    }).catch(() => {})
    if (trackProgress) {
      timer = setInterval(() => {
        if (tasks.value.some(task => task.state === 'active')) void refresh()
      }, 350)
    }
  })
  onUnmounted(() => {
    alive = false
    clearInterval(timer)
    unlisten?.()
  })

  return { tasks, loading, error, refresh }
}
