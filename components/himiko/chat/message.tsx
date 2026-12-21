'use client'

import { useState } from 'react'
import { Bot, LoaderCircle, Pencil, RotateCw, Volume2, VolumeX } from 'lucide-react'
import { CopyButton, Markdown } from './markdown'

export type Msg = { id?: string; role: string; content: string; model?: string | null }

const act = 'inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground disabled:opacity-40'

export function MessageView({ m, last, busy, speaking, canSpeak, onSpeak, onRegenerate, onEdit }: {
  m: Msg; last: boolean; busy: boolean; speaking: boolean; canSpeak: boolean
  onSpeak: () => void; onRegenerate: () => void; onEdit: (text: string) => void
}) {
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState(m.content)

  if (m.role === 'user') {
    return (
      <li className="msg-in flex flex-col items-end gap-1">
        {editing ? (
          <div className="w-full max-w-[90%] rounded-2xl border border-primary bg-card p-2">
            <textarea aria-label="Editar mensaje" value={draft} onChange={(e) => setDraft(e.target.value)} rows={Math.min(8, draft.split('\n').length + 1)}
              className="w-full resize-none bg-transparent p-2 text-[15px] focus-visible:outline-none" />
            <div className="flex justify-end gap-2 p-1">
              <button className="rounded-lg bg-secondary px-3 py-1.5 text-sm" onClick={() => { setEditing(false); setDraft(m.content) }}>Cancelar</button>
              <button disabled={!draft.trim()} className="rounded-lg bg-primary px-3 py-1.5 text-sm font-medium text-primary-foreground disabled:opacity-50"
                onClick={() => { setEditing(false); onEdit(draft.trim()) }}>Enviar de nuevo</button>
            </div>
          </div>
        ) : (
          <>
            <div className="max-w-[90%] rounded-2xl rounded-br-md bg-primary px-4 py-2.5 text-primary-foreground">
              <p className="whitespace-pre-wrap break-words text-[15px] leading-relaxed">{m.content}</p>
            </div>
            {m.id && !busy && (
              <button className={act} onClick={() => { setDraft(m.content); setEditing(true) }}><Pencil className="size-3.5" aria-hidden />Editar</button>
            )}
          </>
        )}
      </li>
    )
  }

  return (
    <li className="msg-in flex gap-3">
      <span className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full bg-primary/15 text-primary"><Bot className="size-4" aria-hidden /></span>
      <div className="min-w-0 flex-1">
        {m.content ? <Markdown text={m.content} /> : (
          <p className="flex items-center gap-1.5 py-2 text-sm text-muted-foreground" role="status">
            <span className="size-1.5 animate-pulse rounded-full bg-primary" /><span className="size-1.5 animate-pulse rounded-full bg-primary [animation-delay:150ms]" /><span className="size-1.5 animate-pulse rounded-full bg-primary [animation-delay:300ms]" />
            <span className="ml-1">{m.model ? `Generando con ${m.model}…` : 'Preparando modelo…'}</span>
          </p>
        )}
        {busy && last && m.model && <p className="mt-1 inline-flex items-center gap-1.5 rounded-full border border-primary/20 bg-primary/5 px-2 py-1 text-xs text-muted-foreground" role="status"><LoaderCircle className="size-3 animate-spin text-primary" aria-hidden />En directo · {m.model}</p>}
        {m.content && !(busy && last) && (
          <div className="mt-1 flex flex-wrap items-center gap-1">
            <CopyButton text={m.content} />
            {canSpeak && (
              <button className={act} onClick={onSpeak} aria-label={speaking ? 'Detener lectura' : 'Leer en voz alta'}>
                {speaking ? <VolumeX className="size-3.5" aria-hidden /> : <Volume2 className="size-3.5" aria-hidden />}{speaking ? 'Detener' : 'Escuchar'}
              </button>
            )}
            {last && <button className={act} onClick={onRegenerate} disabled={busy}><RotateCw className="size-3.5" aria-hidden />Regenerar</button>}
          </div>
        )}
        {m.content && m.model && <p className="mt-1 truncate text-xs text-muted-foreground/70">{m.model}{busy && last ? ' · generando' : ''}</p>}
      </div>
    </li>
  )
}
