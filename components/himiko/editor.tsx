'use client'

import { useEffect, useState } from 'react'
import { api, refresh, useApi } from '@/lib/api'
import { Btn, Card, inputCls, Model, ModelSelect, NeedProject, Notice, Page, splitKey, useAction, useProject } from './kit'

type Entry = { path: string; is_dir: boolean }
type Change = { path: string; content: string | null }
type Proposal = { summary?: string; diff: string; changes: Change[] }

const LANGS: Record<string, string> = { rs: 'Rust', kt: 'Kotlin', java: 'Java', ts: 'TypeScript', tsx: 'TypeScript', js: 'JavaScript', py: 'Python', c: 'C', cpp: 'C++', go: 'Go', html: 'HTML', css: 'CSS', json: 'JSON', md: 'Markdown', toml: 'TOML', yml: 'YAML', yaml: 'YAML', xml: 'XML', gradle: 'Gradle' }

export function CodeEditor() {
  const { id } = useProject()
  const { data: tree = [] } = useApi<Entry[]>(id ? `/projects/${id}/tree` : null)
  const { data: models = [] } = useApi<Model[]>('/models')
  const [path, setPath] = useState('')
  const [text, setText] = useState('')
  const [dirty, setDirty] = useState(false)
  const act = useAction()
  const agent = useAction()
  const [instruction, setInstruction] = useState('')
  const [model, setModel] = useState('')
  const [consent, setConsent] = useState(false)
  const [proposal, setProposal] = useState<Proposal | null>(null)
  const [allowDelete, setAllowDelete] = useState(false)
  const [undoData, setUndoData] = useState<{ restore_id: string; changes: Change[] } | null>(null)

  useEffect(() => {
    if (!id || !path) return
    api(`/projects/${id}/file?path=${encodeURIComponent(path)}`).then((d) => { setText(d.content); setDirty(false) }).catch(() => setText(''))
  }, [id, path])

  if (!id) return <Page title="Code Editor"><NeedProject /></Page>
  const files = tree.filter((e) => !e.is_dir)
  const ext = path.split('.').pop() ?? ''
  const save = () => act.run(async () => { await api(`/projects/${id}/file?path=${encodeURIComponent(path)}`, { method: 'PUT', body: { content: text } }); setDirty(false) }, 'Guardado')

  return (
    <Page title="Code Editor" subtitle="Editor de texto con guardado seguro y Coding Agent con diff, aprobación y restauración.">
      <Card>
        <div className="flex flex-wrap items-center gap-3">
          <select aria-label="Archivo" value={path} onChange={(e) => { if (!dirty || confirm('Hay cambios sin guardar. ¿Descartarlos?')) setPath(e.target.value) }} className={`${inputCls} max-w-xs`}>
            <option value="">Elegir archivo…</option>
            {files.map((f) => <option key={f.path}>{f.path}</option>)}
          </select>
          {path && <span className="text-xs text-muted-foreground">{LANGS[ext] ?? 'Texto'}{dirty && ' · sin guardar'}</span>}
          <Btn className="ml-auto" disabled={!path || !dirty} busy={act.busy} onClick={save}>Guardar</Btn>
        </div>
        <textarea
          aria-label="Contenido del archivo" spellCheck={false} disabled={!path} value={text}
          onChange={(e) => { setText(e.target.value); setDirty(true) }}
          onKeyDown={(e) => { if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); save() } }}
          className={`${inputCls} mt-3 h-96 resize-y font-mono text-xs leading-relaxed`}
        />
        <div className="mt-2"><Notice error={act.error} ok={act.ok} /></div>
      </Card>

      <Card title="Coding Agent">
        <p className="mb-3 text-xs text-muted-foreground">El agente solo propone cambios. Nada se escribe hasta que apruebes el diff, y se crea un punto de restauración antes de aplicar.</p>
        <div className="flex flex-col gap-3">
          <textarea aria-label="Instrucción" rows={2} placeholder="Qué debe cambiar…" value={instruction} onChange={(e) => setInstruction(e.target.value)} className={inputCls} />
          <div className="grid gap-3 md:grid-cols-2">
            <ModelSelect models={models} value={model} onChange={setModel} />
            <label className="flex items-start gap-2 text-xs text-muted-foreground"><input className="mt-0.5" type="checkbox" checked={consent} onChange={(e) => setConsent(e.target.checked)} />Autorizo enviar {path ? `«${path}»` : 'el archivo abierto'} al proveedor de IA seleccionado.</label>
          </div>
          <Btn className="self-start" busy={agent.busy} disabled={!path || !model || !consent || !instruction.trim()} onClick={async () => {
            const r = await agent.run(() => api<Proposal>(`/projects/${id}/agent/propose`, { body: { ...splitKey(model), instruction, share_files: [path], consent } }))
            if (r) { setProposal(r); setUndoData(null) }
          }}>Proponer cambios</Btn>
          <Notice error={agent.error} ok={agent.ok} />
        </div>
        {proposal && (
          <div className="mt-4 flex flex-col gap-3">
            {proposal.summary && <p className="text-sm">{proposal.summary}</p>}
            <pre className="max-h-72 overflow-auto rounded-md bg-background p-3 text-xs">{proposal.diff || 'Sin diferencias'}</pre>
            {proposal.changes.some((c) => c.content === null) && <label className="flex items-center gap-2 text-xs text-destructive"><input type="checkbox" checked={allowDelete} onChange={(e) => setAllowDelete(e.target.checked)} />Permitir que el agente ELIMINE archivos</label>}
            <div className="flex gap-2">
              <Btn busy={agent.busy} onClick={async () => {
                const r = await agent.run(() => api<{ restore_id: string }>(`/projects/${id}/agent/apply`, { body: { changes: proposal.changes, approved: true, allow_delete: allowDelete } }), 'Cambios aplicados')
                if (r) { setUndoData({ restore_id: r.restore_id, changes: proposal.changes }); setProposal(null); refresh(`/projects/${id}/tree`); if (path) api(`/projects/${id}/file?path=${encodeURIComponent(path)}`).then((d) => { setText(d.content); setDirty(false) }).catch(() => {}) }
              }}>Aprobar y aplicar</Btn>
              <Btn variant="ghost" onClick={() => setProposal(null)}>Rechazar</Btn>
            </div>
          </div>
        )}
        {undoData && (
          <Btn variant="ghost" className="mt-3" busy={agent.busy} onClick={async () => {
            const r = await agent.run(() => api(`/projects/${id}/agent/undo`, { body: undoData }), 'Cambios restaurados')
            if (r) { setUndoData(null); refresh(`/projects/${id}/tree`); if (path) api(`/projects/${id}/file?path=${encodeURIComponent(path)}`).then((d) => setText(d.content)).catch(() => setText('')) }
          }}>Deshacer último cambio</Btn>
        )}
      </Card>
    </Page>
  )
}
