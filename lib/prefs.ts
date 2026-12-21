'use client'

import { useCallback, useEffect, useState } from 'react'
import { DEFAULT_VOICE, type VoicePrefs } from './voice'

/** Preferencias de la interfaz. Se guardan en el dispositivo (localStorage); nunca contienen secretos. */
export type Theme = 'system' | 'light' | 'dark'

export function applyTheme(t: Theme) {
  const dark = t === 'dark' || (t === 'system' && matchMedia('(prefers-color-scheme: dark)').matches)
  document.documentElement.classList.toggle('dark', dark)
}

function read<T>(key: string, fallback: T): T {
  try { const v = localStorage.getItem(key); return v ? { ...fallback, ...JSON.parse(v) } : fallback } catch { return fallback }
}

export function useTheme() {
  const [theme, setTheme] = useState<Theme>('system')
  useEffect(() => { try { setTheme((localStorage.getItem('himiko-theme') as Theme) || 'system') } catch { /* sin almacenamiento */ } }, [])
  useEffect(() => {
    if (theme !== 'system') return
    const mq = matchMedia('(prefers-color-scheme: dark)')
    const on = () => applyTheme('system')
    mq.addEventListener('change', on)
    return () => mq.removeEventListener('change', on)
  }, [theme])
  const set = useCallback((t: Theme) => {
    setTheme(t)
    try { localStorage.setItem('himiko-theme', t) } catch { /* sin almacenamiento */ }
    applyTheme(t)
  }, [])
  return [theme, set] as const
}

export function useVoicePrefs() {
  const [prefs, setPrefs] = useState<VoicePrefs & { autoRead: boolean }>({ ...DEFAULT_VOICE, autoRead: false })
  useEffect(() => { setPrefs(read('himiko-voice', { ...DEFAULT_VOICE, autoRead: false })) }, [])
  const update = useCallback((p: Partial<VoicePrefs & { autoRead: boolean }>) => {
    setPrefs((cur) => {
      const next = { ...cur, ...p }
      try { localStorage.setItem('himiko-voice', JSON.stringify(next)) } catch { /* sin almacenamiento */ }
      return next
    })
  }, [])
  return [prefs, update] as const
}

/** Último modelo elegido (clave "proveedor\0modelo" o "auto"). */
export function useStoredModel() {
  const [m, setM] = useState('auto')
  useEffect(() => { try { setM(localStorage.getItem('himiko-model') || 'auto') } catch { /* sin almacenamiento */ } }, [])
  const set = useCallback((v: string) => { setM(v); try { localStorage.setItem('himiko-model', v) } catch { /* sin almacenamiento */ } }, [])
  return [m, set] as const
}

/** Permite que el modo Automático use modelos de pago (por defecto, no). */
export function useAllowPaid() {
  const [v, setV] = useState(false)
  useEffect(() => { try { setV(localStorage.getItem('himiko-allow-paid') === '1') } catch { /* sin almacenamiento */ } }, [])
  const set = useCallback((x: boolean) => { setV(x); try { localStorage.setItem('himiko-allow-paid', x ? '1' : '0') } catch { /* sin almacenamiento */ } }, [])
  return [v, set] as const
}
