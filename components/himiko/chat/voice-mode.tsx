'use client'

import { Headphones, Mic, Square, X } from 'lucide-react'

export type VoiceState = 'off' | 'listening' | 'thinking' | 'speaking'

const LABEL: Record<Exclude<VoiceState, 'off'>, string> = {
  listening: 'Te escucho…', thinking: 'Pensando…', speaking: 'Hablando…',
}

/** Pantalla del modo conversación por voz: escuchar → responder → leer la respuesta → volver a escuchar. */
export function VoiceOverlay({ state, heard, speakOnly, onStop, onInterrupt }: {
  state: Exclude<VoiceState, 'off'>; heard: string; speakOnly: boolean; onStop: () => void; onInterrupt: () => void
}) {
  return (
    <div role="dialog" aria-modal="true" aria-label="Conversación por voz" className="fixed inset-0 z-50 flex flex-col items-center justify-between bg-background/95 px-6 pb-[max(2rem,env(safe-area-inset-bottom))] pt-[max(2rem,env(safe-area-inset-top))] backdrop-blur">
      <button aria-label="Cerrar conversación por voz" onClick={onStop} className="self-end rounded-full p-2.5 hover:bg-secondary"><X className="size-6" /></button>
      <div className="flex flex-col items-center gap-6 text-center">
        <div className={`flex size-32 items-center justify-center rounded-full ${state === 'listening' ? 'mic-listening bg-destructive text-white' : 'bg-primary/15 text-primary'}`}>
          {state === 'speaking' ? <Headphones className="size-14" aria-hidden /> : <Mic className="size-14" aria-hidden />}
        </div>
        <p className="text-xl font-medium" role="status">{LABEL[state]}</p>
        <p className="min-h-12 max-w-sm text-pretty text-muted-foreground">{state === 'listening' ? heard || 'Habla con naturalidad.' : heard}</p>
        {speakOnly && <p className="max-w-xs text-xs text-muted-foreground">Este dispositivo no ofrece lectura en voz alta: verás las respuestas escritas en el chat.</p>}
      </div>
      <div className="flex gap-3">
        {(state === 'speaking' || state === 'thinking') && (
          <button onClick={onInterrupt} className="flex items-center gap-2 rounded-full bg-secondary px-6 py-3 text-sm font-medium hover:bg-secondary/70"><Square className="size-4" fill="currentColor" aria-hidden />{state === 'speaking' ? 'Dejar de hablar' : 'Detener'}</button>
        )}
        <button onClick={onStop} className="rounded-full bg-destructive px-6 py-3 text-sm font-medium text-white hover:opacity-90">Terminar</button>
      </div>
    </div>
  )
}
