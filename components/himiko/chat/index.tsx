'use client'

import { useCallback, useEffect, useRef, useState } from 'react'
import Image from 'next/image'
import { Headphones, Menu, SquarePen } from 'lucide-react'
import { api, errMsg, refresh, streamChat, useApi } from '@/lib/api'
import { useAllowPaid, useStoredModel, useVoicePrefs } from '@/lib/prefs'
import { canListen, canSpeak, listen, listenError, speak, type Listener } from '@/lib/voice'
import { isSelectable, modelKey, splitKey, type Model } from '../kit'
import { Composer, type Attachment } from './composer'
import { ConfirmDialog, PromptDialog } from './dialogs'
import { MessageView, type Msg } from './message'
import { AUTO, ModelPicker } from './model-picker'
import { Sidebar, type Conv } from './sidebar'
import { VoiceOverlay, type VoiceState } from './voice-mode'

const MAX_ATTACH = 200_000

export function Chat({ onNavigate }: { onNavigate: (view: string) => void }) {
  const [search, setSearch] = useState('')
  const convKey = `/conversations?q=${encodeURIComponent(search)}`
  const { data: convs = [] } = useApi<Conv[]>(convKey)
  const { data: models = [], error: modelsError } = useApi<Model[]>('/models')
  const [cid, setCid] = useState<string | null>(null)
  const [msgs, setMsgs] = useState<Msg[]>([])
  const [target, setTarget] = useStoredModel()
  const [allowPaid] = useAllowPaid()
  const [prefs] = useVoicePrefs()
  const [input, setInput] = useState('')
  const [attachments, setAttachments] = useState<Attachment[]>([])
  const [streaming, setStreaming] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [drawer, setDrawer] = useState(false)
  const [renaming, setRenaming] = useState<Conv | null>(null)
  const [deleting, setDeleting] = useState<Conv | null>(null)
  const [speakingIdx, setSpeakingIdx] = useState<number | null>(null)
  const [dictating, setDictating] = useState(false)
  const [voice, setVoice] = useState<VoiceState>('off')
  const [heard, setHeard] = useState('')

  const abort = useRef<AbortController | null>(null)
  const scroller = useRef<HTMLDivElement>(null)
  const stick = useRef(true)
  const stopSpeech = useRef<(() => void) | null>(null)
  const dictation = useRef<Listener | null>(null)
  const voiceOn = useRef(false)
  const voiceListener = useRef<Listener | null>(null)
  const prefsRef = useRef(prefs)
  prefsRef.current = prefs

  const hasUsable = models.some(isSelectable)
  // Si el modelo elegido ya no está disponible o fue bloqueado, se vuelve a Automático.
  const effectiveTarget = target === AUTO || models.some((m) => isSelectable(m) && modelKey(m) === target) ? target : AUTO

  useEffect(() => {
    const el = scroller.current
    if (el && stick.current) el.scrollTop = el.scrollHeight
  }, [msgs])

  useEffect(() => () => {
    voiceOn.current = false
    dictation.current?.stop(); voiceListener.current?.stop(); stopSpeech.current?.(); abort.current?.abort()
    if (canSpeak() && typeof window !== 'undefined' && 'speechSynthesis' in window) window.speechSynthesis.cancel()
  }, [])

  const loadConversation = useCallback(async (id: string) => {
    const d = await api<{ messages: Msg[] }>(`/conversations/${id}`)
    setMsgs(d.messages)
  }, [])

  async function open(id: string) {
    stopAllSpeech()
    try { await loadConversation(id); setCid(id); setError(null); setDrawer(false); stick.current = true } catch (e) { setError(errMsg(e)) }
  }

  function newConversation() {
    stopAllSpeech()
    abort.current?.abort()
    setCid(null); setMsgs([]); setError(null); setInput(''); setAttachments([]); setDrawer(false)
  }

  function stopAllSpeech() {
    stopSpeech.current?.(); stopSpeech.current = null; setSpeakingIdx(null)
  }

  /** Envía un mensaje (o regenera / edita) y devuelve el texto completo de la respuesta. */
  async function send(text: string, opts: { regenerate?: boolean; editFrom?: string; editIndex?: number } = {}): Promise<string> {
    if (streaming) return ''
    stopAllSpeech()
    setError(null); setNotice(null); setStreaming(true); stick.current = true
    let base: Msg[]
    if (opts.regenerate) base = msgs.at(-1)?.role === 'assistant' ? msgs.slice(0, -1) : msgs
    else if (opts.editFrom !== undefined) base = [...msgs.slice(0, opts.editIndex ?? msgs.length), { role: 'user', content: text }]
    else base = [...msgs, { role: 'user', content: text }]
    setMsgs([...base, { role: 'assistant', content: '' }])
    const ac = new AbortController(); abort.current = ac
    const sel = effectiveTarget === AUTO ? { provider: 'auto', mode: 'auto', allow_paid: allowPaid } : splitKey(effectiveTarget)
    let id = cid
    let acc = ''
    try {
      await streamChat({ conversation_id: cid, message: text, regenerate: !!opts.regenerate, edit_from: opts.editFrom, ...sel }, (e) => {
        if (e.type === 'meta') { id = e.conversation_id; setCid(id) }
        if (e.type === 'delta') { acc += e.t; setMsgs((m) => m.map((x, i) => (i === m.length - 1 ? { ...x, content: x.content + e.t } : x))) }
        if (e.type === 'model') setMsgs((m) => m.map((x, i) => (i === m.length - 1 ? { ...x, model: `${e.provider}/${e.model}` } : x)))
        if (e.type === 'switch') setNotice(`Se cambió de «${e.from}» a «${e.to}»: ${e.reason}`)
        if (e.type === 'error') setError(e.message)
      }, ac.signal)
    } catch (e) {
      if ((e as Error).name !== 'AbortError') setError(errMsg(e))
    } finally {
      setStreaming(false); abort.current = null
      if (id) {
        api(`/chat/${id}/cancel`, { method: 'POST', body: {} }).catch(() => {})
        // Recarga desde el núcleo para obtener los identificadores (necesarios para editar).
        try { await loadConversation(id) } catch { /* se mantiene lo que ya se ve */ }
      }
      refresh(convKey)
    }
    if (!acc && !opts.regenerate) setMsgs((m) => (m.at(-1)?.role === 'assistant' && !m.at(-1)?.content ? m.slice(0, -1) : m))
    return acc
  }

  function submit() {
    const files = attachments.map((a) => `\n\n[Archivo adjunto: ${a.name}]\n\`\`\`\n${a.text}\n\`\`\``).join('')
    const text = `${input.trim()}${files}`.trim()
    if (!text) return
    setInput(''); setAttachments([])
    void send(text).then((reply) => { if (reply && prefsRef.current.autoRead && canSpeak()) readAloud(reply, null) })
  }

  function readAloud(text: string, idx: number | null) {
    stopAllSpeech()
    setSpeakingIdx(idx)
    stopSpeech.current = speak(text, prefsRef.current, () => setSpeakingIdx(null), (m) => { setError(m); setSpeakingIdx(null) })
  }

  async function attach(files: FileList) {
    for (const f of Array.from(files)) {
      if (f.type.startsWith('image/') || f.type === 'application/pdf' || /\.(docx?|xlsx?|pptx?|pdf|png|jpe?g|gif|webp)$/i.test(f.name)) {
        setError(`«${f.name}»: por ahora solo se pueden adjuntar documentos de texto o código. Las imágenes, PDF y Office aún no los procesa el núcleo.`)
        continue
      }
      if (f.size > MAX_ATTACH) { setError(`«${f.name}» es demasiado grande (máximo ${MAX_ATTACH / 1000} KB).`); continue }
      try {
        const text = await f.text()
        if (text.includes('\u0000')) { setError(`«${f.name}» no parece un archivo de texto.`); continue }
        setAttachments((a) => [...a, { name: f.name, text }])
      } catch { setError(`No se pudo leer «${f.name}».`) }
    }
  }

  function toggleDictation() {
    if (dictating) { dictation.current?.stop(); return }
    if (!canListen()) { setError('El dictado por voz no está disponible en este dispositivo. Usa el micrófono del teclado de Android.'); return }
    setError(null)
    const prefix = input ? `${input.trimEnd()} ` : ''
    setDictating(true)
    dictation.current = listen({
      onText: (t) => setInput(prefix + t),
      onFinal: (t) => setInput(prefix + t),
      onError: (m) => setError(m),
      onEnd: () => { setDictating(false); dictation.current = null },
    })
    if (!dictation.current) setDictating(false)
  }

  /* ---- Modo conversación por voz ---- */
  function endVoice() {
    voiceOn.current = false
    voiceListener.current?.stop(); voiceListener.current = null
    stopAllSpeech()
    setVoice('off'); setHeard('')
  }

  function interruptVoice() {
    if (voice === 'speaking') { stopAllSpeech(); if (voiceOn.current) listenOnce() }
    else if (voice === 'thinking') abort.current?.abort()
  }

  function listenOnce(silences = 0) {
    if (!voiceOn.current) return
    setHeard(''); setVoice('listening')
    let gotFinal = false, failed = false
    const l = listen({
      onText: setHeard,
      onFinal: (t) => { gotFinal = true; void handleHeard(t) },
      onError: (m) => { if (m === listenError('no-speech')) return; failed = true; setError(m); endVoice() },
      onEnd: () => {
        voiceListener.current = null
        if (gotFinal || failed || !voiceOn.current) return
        if (silences >= 2) { setError('No te oí. He terminado la conversación por voz.'); endVoice() } else listenOnce(silences + 1)
      },
    })
    if (!l) { endVoice(); return }
    voiceListener.current = l
  }

  async function handleHeard(text: string) {
    if (!voiceOn.current) return
    setVoice('thinking'); setHeard(text)
    const reply = await send(text)
    if (!voiceOn.current) return
    if (!reply) { endVoice(); return }
    if (!canSpeak()) { listenOnce(); return }
    setVoice('speaking')
    stopSpeech.current = speak(reply, prefsRef.current, () => { stopSpeech.current = null; listenOnce() }, (m) => { setError(m); endVoice() })
  }

  function startVoice() {
    if (!canListen()) {
      setError('La conversación por voz necesita reconocimiento de voz, que este dispositivo no ofrece en la aplicación. Puedes escribir y usar «Escuchar» para oír las respuestas.')
      return
    }
    if (!hasUsable) { setError('Primero conecta un proveedor y elige un modelo.'); return }
    setError(null); voiceOn.current = true
    listenOnce()
  }

  const empty = msgs.length === 0

  return (
    <div className="flex h-full min-h-0">
      {drawer && <button aria-label="Cerrar menú" className="fixed inset-0 z-30 bg-black/50 md:hidden" onClick={() => setDrawer(false)} />}
      <aside className={`fixed inset-y-0 left-0 z-40 w-72 border-r border-sidebar-border bg-sidebar pt-[env(safe-area-inset-top)] transition-transform duration-200 md:static md:z-auto md:translate-x-0 md:pt-0 ${drawer ? 'translate-x-0' : '-translate-x-full'}`}>
        <Sidebar convs={convs} activeId={cid} search={search} onSearch={setSearch} onNew={newConversation} onOpen={open}
          onRename={setRenaming} onDelete={setDeleting} onNavigate={(v) => { setDrawer(false); onNavigate(v) }} />
      </aside>

      <section className="flex min-w-0 flex-1 flex-col">
        <header className="flex items-center gap-2 border-b border-border px-3 pb-2 pt-[max(0.5rem,env(safe-area-inset-top))]">
          <button aria-label="Abrir historial y menú" onClick={() => setDrawer(true)} className="rounded-full p-2 hover:bg-secondary md:hidden"><Menu className="size-5" /></button>
          <ModelPicker models={models} value={effectiveTarget} onChange={setTarget} onManage={() => onNavigate('models')} />
          <span className="flex-1" />
          <button aria-label="Conversación por voz" title="Conversación por voz" onClick={startVoice} className="rounded-full p-2 text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground"><Headphones className="size-5" /></button>
          <button aria-label="Nueva conversación" title="Nueva conversación" onClick={newConversation} className="rounded-full p-2 text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground"><SquarePen className="size-5" /></button>
        </header>

        <div ref={scroller} onScroll={(e) => { const el = e.currentTarget; stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80 }} className="min-h-0 flex-1 overflow-y-auto" aria-live="polite">
          <div className="mx-auto flex min-h-full w-full max-w-3xl flex-col px-4 py-4">
            {empty ? (
              <div className="msg-in m-auto flex max-w-md flex-col items-center gap-3 py-10 text-center">
                <Image src="/icon.png" alt="HIMIKO IA" width={84} height={84} priority className="size-20 rounded-2xl border border-border object-contain" />
                <p className="text-xs font-medium uppercase tracking-widest text-muted-foreground">HIMIKO IA</p>
                <h1 className="text-balance text-2xl font-semibold">¿En qué puedo ayudarte?</h1>
                {modelsError ? (
                  <p className="text-sm text-muted-foreground">No se pudo contactar con el núcleo de HIMIKO. Cierra y vuelve a abrir la aplicación.</p>
                ) : !hasUsable ? (
                  <>
                    <p className="text-pretty text-sm text-muted-foreground">Para empezar, conecta un proveedor de IA (por ejemplo Ollama, OpenAI, Anthropic o Gemini) y busca sus modelos.</p>
                    <button onClick={() => onNavigate('models')} className="rounded-full bg-primary px-5 py-2.5 text-sm font-medium text-primary-foreground hover:opacity-90">Conectar un proveedor</button>
                  </>
                ) : (
                  <p className="text-pretty text-sm text-muted-foreground">Escribe abajo, o pulsa el micrófono para dictar. Tu historial se guarda solo en este dispositivo.</p>
                )}
              </div>
            ) : (
              <ul className="flex flex-col gap-6">
                {msgs.map((m, i) => (
                  <MessageView key={m.id ?? `t${i}`} m={m} last={i === msgs.length - 1} busy={streaming} speaking={speakingIdx === i} canSpeak={canSpeak()}
                    onSpeak={() => (speakingIdx === i ? stopAllSpeech() : readAloud(m.content, i))}
                    onRegenerate={() => void send('', { regenerate: true })}
                    onEdit={(t) => void send(t, { editFrom: m.id, editIndex: i })} />
                ))}
              </ul>
            )}
          </div>
        </div>

        {notice && (
          <div role="status" className="mx-auto mb-2 flex w-full max-w-3xl items-start gap-2 px-3">
            <p className="flex-1 rounded-xl border border-border bg-secondary/60 px-3 py-2 text-sm text-muted-foreground">{notice}</p>
            <button onClick={() => setNotice(null)} className="rounded-lg px-2 py-2 text-sm text-muted-foreground hover:text-foreground">Cerrar</button>
          </div>
        )}
        {error && (
          <div role="alert" className="mx-auto mb-2 flex w-full max-w-3xl items-start gap-2 px-3">
            <p className="flex-1 rounded-xl border border-destructive/50 bg-destructive/10 px-3 py-2 text-sm text-destructive">{error}</p>
            <button onClick={() => setError(null)} className="rounded-lg px-2 py-2 text-sm text-muted-foreground hover:text-foreground">Cerrar</button>
          </div>
        )}
        <Composer value={input} onChange={setInput} onSend={submit} onStop={() => abort.current?.abort()} streaming={streaming}
          attachments={attachments} onAttach={attach} onRemoveAttachment={(i) => setAttachments((a) => a.filter((_, j) => j !== i))}
          canDictate={canListen()} dictating={dictating} onDictate={toggleDictation} />
      </section>

      {voice !== 'off' && <VoiceOverlay state={voice} heard={heard} speakOnly={!canSpeak()} onStop={endVoice} onInterrupt={interruptVoice} />}
      {renaming && <PromptDialog title="Renombrar conversación" initial={renaming.title} confirmLabel="Guardar" onClose={() => setRenaming(null)}
        onSubmit={async (t) => { try { await api(`/conversations/${renaming.id}`, { method: 'PATCH', body: { title: t } }); refresh(convKey) } catch (e) { setError(errMsg(e)) } }} />}
      {deleting && <ConfirmDialog title="¿Eliminar conversación?" text={`«${deleting.title}» se borrará de este dispositivo. No se puede deshacer.`} confirmLabel="Eliminar" danger onClose={() => setDeleting(null)}
        onConfirm={async () => { try { await api(`/conversations/${deleting.id}`, { method: 'DELETE' }); if (cid === deleting.id) newConversation(); refresh(convKey) } catch (e) { setError(errMsg(e)) } }} />}
    </div>
  )
}
