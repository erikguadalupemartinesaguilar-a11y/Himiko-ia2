'use client'

import { useEffect, useRef } from 'react'
import { Mic, Paperclip, Send, Square, X } from 'lucide-react'

export type Attachment = { name: string; text: string }

export function Composer({ value, onChange, onSend, onStop, streaming, attachments, onAttach, onRemoveAttachment, canDictate, dictating, onDictate }: {
  value: string; onChange: (v: string) => void; onSend: () => void; onStop: () => void; streaming: boolean
  attachments: Attachment[]; onAttach: (files: FileList) => void; onRemoveAttachment: (i: number) => void
  canDictate: boolean; dictating: boolean; onDictate: () => void
}) {
  const ta = useRef<HTMLTextAreaElement>(null)
  const file = useRef<HTMLInputElement>(null)
  useEffect(() => {
    const el = ta.current
    if (!el) return
    el.style.height = 'auto'
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`
  }, [value])
  const can = value.trim().length > 0 || attachments.length > 0

  return (
    <div className="mx-auto w-full max-w-3xl px-3 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
      {attachments.length > 0 && (
        <ul className="mb-2 flex flex-wrap gap-2">
          {attachments.map((a, i) => (
            <li key={`${a.name}-${i}`} className="flex items-center gap-1.5 rounded-full border border-border bg-card py-1 pl-3 pr-1.5 text-xs">
              <span className="max-w-40 truncate">{a.name}</span>
              <button aria-label={`Quitar ${a.name}`} onClick={() => onRemoveAttachment(i)} className="rounded-full p-1 hover:bg-secondary"><X className="size-3" /></button>
            </li>
          ))}
        </ul>
      )}
      <form onSubmit={(e) => { e.preventDefault(); if (!streaming && can) onSend() }}
        className="flex items-end gap-1 rounded-3xl border border-border bg-card p-1.5 shadow-sm focus-within:border-primary">
        <input ref={file} type="file" multiple hidden accept=".txt,.md,.json,.csv,.log,.xml,.yml,.yaml,.toml,.html,.css,.js,.ts,.tsx,.jsx,.py,.rs,.kt,.java,.sh,.sql,.c,.cpp,.h,.go,text/*"
          onChange={(e) => { if (e.target.files?.length) onAttach(e.target.files); e.target.value = '' }} />
        <button type="button" aria-label="Adjuntar documento de texto" onClick={() => file.current?.click()} className="rounded-full p-2.5 text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground"><Paperclip className="size-5" /></button>
        <textarea ref={ta} rows={1} aria-label="Mensaje" value={value} placeholder={dictating ? 'Escuchando… habla ahora' : 'Escribe un mensaje…'}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing && e.keyCode !== 229 && matchMedia('(pointer: fine)').matches) { e.preventDefault(); if (!streaming && can) onSend() } }}
          className="max-h-44 min-h-10 flex-1 resize-none bg-transparent px-2 py-2.5 text-[15px] placeholder:text-muted-foreground focus-visible:outline-none" />
        <button type="button" onClick={onDictate} aria-pressed={dictating}
          aria-label={canDictate ? (dictating ? 'Dejar de escuchar' : 'Dictar con el micrófono') : 'Dictado no disponible en este dispositivo'}
          className={`rounded-full p-2.5 transition-colors ${dictating ? 'mic-listening bg-destructive text-white' : 'text-muted-foreground hover:bg-secondary hover:text-foreground'} ${canDictate ? '' : 'opacity-50'}`}>
          <Mic className="size-5" />
        </button>
        {streaming ? (
          <button type="button" onClick={onStop} aria-label="Detener generación" className="rounded-full bg-foreground p-2.5 text-background transition-opacity hover:opacity-80"><Square className="size-5" fill="currentColor" /></button>
        ) : (
          <button type="submit" disabled={!can} aria-label="Enviar" className="rounded-full bg-primary p-2.5 text-primary-foreground transition-opacity hover:opacity-90 disabled:opacity-40"><Send className="size-5" /></button>
        )}
      </form>
    </div>
  )
}
