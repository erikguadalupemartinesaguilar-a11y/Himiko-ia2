import useSWR, { mutate } from 'swr'

/** En Tauri/exportación se define NEXT_PUBLIC_CORE_URL; en web, /api se reenvía al núcleo Rust. */
export const BASE = process.env.NEXT_PUBLIC_CORE_URL ?? ''

export class ApiError extends Error {}

declare global {
  interface Window { __HIMIKO_TOKEN__?: string }
}

/** En la app Android/Tauri el núcleo Rust exige un token por arranque (lo inyecta la cáscara nativa). */
export function authHeaders(extra: Record<string, string> = {}): Record<string, string> {
  const t = typeof window !== 'undefined' ? window.__HIMIKO_TOKEN__ : undefined
  return t ? { ...extra, 'x-himiko-token': t } : extra
}

/** Descarga un archivo binario de la API (con token) y lo guarda con el nombre indicado. */
export async function downloadFile(path: string, filename: string) {
  const res = await fetch(`${BASE}/api${path}`, { headers: authHeaders() })
  if (!res.ok) throw new ApiError((await res.json().catch(() => null))?.error ?? `Error ${res.status}`)
  const url = URL.createObjectURL(await res.blob())
  const a = document.createElement('a')
  a.href = url
  a.download = filename
  document.body.appendChild(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
}

/** Sube un cuerpo binario a la API (con token). */
export async function uploadBinary(path: string, body: ArrayBuffer) {
  const res = await fetch(`${BASE}/api${path}`, { method: 'POST', headers: authHeaders(), body })
  if (!res.ok) throw new ApiError((await res.json().catch(() => null))?.error ?? `Error ${res.status}`)
}

export async function api<T = any>(path: string, init?: { method?: string; body?: unknown; signal?: AbortSignal }): Promise<T> {
  let res: Response | undefined
  // En Android el núcleo Rust arranca en paralelo a la interfaz: se reintenta hasta que escuche.
  // Se extiende a ~20-25s para cubrir arranques en frío de Android.
  const attempts = BASE ? 50 : 1
  for (let i = 0; i < attempts && !res; i++) {
    try {
      res = await fetch(`${BASE}/api${path}`, {
        method: init?.method ?? (init?.body !== undefined ? 'POST' : 'GET'),
        headers: authHeaders(init?.body !== undefined ? { 'content-type': 'application/json' } : {}),
        body: init?.body !== undefined ? JSON.stringify(init.body) : undefined,
        signal: init?.signal,
      })
    } catch {
      if (init?.signal?.aborted) throw new ApiError('Solicitud cancelada')
      if (i < attempts - 1) await new Promise((r) => setTimeout(r, 500))
    }
  }
  if (!res) throw new ApiError('No se pudo contactar con el núcleo de HIMIKO. ¿Está en ejecución?')
  const text = await res.text()
  let data: any = null
  try { data = text ? JSON.parse(text) : null } catch { data = text }
  if (!res.ok) throw new ApiError(data?.error ?? `Error ${res.status}`)
  return data as T
}

export function useApi<T = any>(path: string | null) {
  return useSWR<T>(path, (p: string) => api<T>(p), { revalidateOnFocus: false })
}
export const refresh = (path: string) => mutate(path)

export type ChatEvent =
  | { type: 'meta'; conversation_id: string }
  | { type: 'model'; provider: string; model: string }
  | { type: 'switch'; from: string; to: string; reason: string }
  | { type: 'delta'; t: string }
  | { type: 'done'; cancelled: boolean }
  | { type: 'error'; message: string }

/** Lee el SSE del chat. Abortar la señal corta la conexión y el núcleo cancela la generación. */
export async function streamChat(body: unknown, onEvent: (e: ChatEvent) => void, signal: AbortSignal) {
  const res = await fetch(`${BASE}/api/chat`, {
    method: 'POST',
    headers: authHeaders({ 'content-type': 'application/json' }),
    body: JSON.stringify(body),
    signal,
  })
  if (!res.ok || !res.body) {
    const d = await res.json().catch(() => null)
    throw new ApiError(d?.error ?? `Error ${res.status}`)
  }
  const reader = res.body.getReader()
  const dec = new TextDecoder()
  let buf = ''
  for (;;) {
    const { value, done } = await reader.read()
    if (done) break
    buf += dec.decode(value, { stream: true })
    let i
    while ((i = buf.indexOf('\n\n')) >= 0) {
      const block = buf.slice(0, i)
      buf = buf.slice(i + 2)
      const type = /^event: (.*)$/m.exec(block)?.[1]
      const data = /^data: (.*)$/m.exec(block)?.[1]
      if (type && data) onEvent({ type, ...JSON.parse(data) } as ChatEvent)
    }
  }
}

export const errMsg = (e: unknown) => (e instanceof Error ? e.message : String(e))
