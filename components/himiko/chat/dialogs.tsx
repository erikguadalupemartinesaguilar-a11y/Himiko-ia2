'use client'

import { useEffect, useRef, useState, type ReactNode } from 'react'

/* Diálogos propios: window.prompt/confirm no son fiables en el WebView de Android. */

function Modal({ title, children, onClose }: { title: string; children: ReactNode; onClose: () => void }) {
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose() }
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  }, [onClose])
  return (
    <div className="fixed inset-0 z-50 flex items-end justify-center bg-black/50 p-4 sm:items-center" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div role="dialog" aria-modal="true" aria-label={title} className="msg-in w-full max-w-sm rounded-2xl border border-border bg-card p-5 shadow-xl">
        <h2 className="text-base font-semibold">{title}</h2>
        {children}
      </div>
    </div>
  )
}

const btn = 'rounded-lg px-4 py-2 text-sm font-medium transition-colors disabled:opacity-50'

export function ConfirmDialog({ title, text, confirmLabel, danger, onConfirm, onClose }: {
  title: string; text: string; confirmLabel: string; danger?: boolean; onConfirm: () => void; onClose: () => void
}) {
  return (
    <Modal title={title} onClose={onClose}>
      <p className="mt-2 text-sm text-muted-foreground">{text}</p>
      <div className="mt-5 flex justify-end gap-2">
        <button className={`${btn} bg-secondary hover:bg-secondary/70`} onClick={onClose}>Cancelar</button>
        <button className={`${btn} ${danger ? 'bg-destructive text-white hover:opacity-90' : 'bg-primary text-primary-foreground hover:opacity-90'}`} onClick={() => { onConfirm(); onClose() }}>{confirmLabel}</button>
      </div>
    </Modal>
  )
}

export function PromptDialog({ title, initial, confirmLabel, onSubmit, onClose }: {
  title: string; initial: string; confirmLabel: string; onSubmit: (v: string) => void; onClose: () => void
}) {
  const [v, setV] = useState(initial)
  const ref = useRef<HTMLInputElement>(null)
  useEffect(() => { ref.current?.focus(); ref.current?.select() }, [])
  const ok = v.trim().length > 0
  return (
    <Modal title={title} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); if (ok) { onSubmit(v.trim()); onClose() } }}>
        <input ref={ref} value={v} onChange={(e) => setV(e.target.value)} maxLength={120} aria-label={title}
          className="mt-3 w-full rounded-lg border border-input bg-background px-3 py-2 text-sm focus-visible:outline-2 focus-visible:outline-ring" />
        <div className="mt-5 flex justify-end gap-2">
          <button type="button" className={`${btn} bg-secondary hover:bg-secondary/70`} onClick={onClose}>Cancelar</button>
          <button type="submit" disabled={!ok} className={`${btn} bg-primary text-primary-foreground hover:opacity-90`}>{confirmLabel}</button>
        </div>
      </form>
    </Modal>
  )
}
