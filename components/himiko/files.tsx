'use client'

import { useState } from 'react'
import { File, Folder, FolderPlus, Pencil, Search, Trash2 } from 'lucide-react'
import { api, refresh, useApi } from '@/lib/api'
import { Btn, Card, Empty, inputCls, NeedProject, Notice, Page, useAction, useProject } from './kit'

type Entry = { path: string; is_dir: boolean }

export function FileManager() {
  const { id } = useProject()
  const { data: tree = [] } = useApi<Entry[]>(id ? `/projects/${id}/tree` : null)
  const [sel, setSel] = useState<string | null>(null)
  const { data: file } = useApi<{ content: string }>(id && sel ? `/projects/${id}/file?path=${encodeURIComponent(sel)}` : null)
  const [q, setQ] = useState('')
  const [content, setContent] = useState(false)
  const { data: hits } = useApi<{ path: string; line?: number; text?: string }[]>(id && q.length > 1 ? `/projects/${id}/search?q=${encodeURIComponent(q)}&content=${content}` : null)
  const act = useAction()
  if (!id) return <Page title="File Manager"><NeedProject /></Page>
  const reload = () => refresh(`/projects/${id}/tree`)
  const p = (s: string) => encodeURIComponent(s)

  return (
    <Page title="File Manager" subtitle="Operaciones restringidas a la carpeta del proyecto. Eliminar pide confirmación.">
      <div className="flex flex-wrap gap-2">
        <Btn variant="ghost" onClick={async () => { const n = prompt('Ruta del nuevo archivo (p. ej. src/main.rs)'); if (n) { await act.run(() => api(`/projects/${id}/file?path=${p(n)}`, { method: 'PUT', body: { content: '' } })); reload() } }}>Nuevo archivo</Btn>
        <Btn variant="ghost" onClick={async () => { const n = prompt('Ruta de la nueva carpeta'); if (n) { await act.run(() => api(`/projects/${id}/mkdir`, { body: { path: n } })); reload() } }}><FolderPlus className="size-4" />Nueva carpeta</Btn>
        <div className="ml-auto flex items-center gap-2">
          <input aria-label="Buscar" placeholder="Buscar…" value={q} onChange={(e) => setQ(e.target.value)} className={`${inputCls} w-48`} />
          <label className="flex items-center gap-1 text-xs text-muted-foreground"><input type="checkbox" checked={content} onChange={(e) => setContent(e.target.checked)} />en contenido</label>
        </div>
      </div>
      <Notice error={act.error} />
      <div className="grid gap-4 md:grid-cols-2">
        <Card title={q.length > 1 ? `Resultados (${hits?.length ?? 0})` : 'Archivos'}>
          {q.length > 1 ? (
            <ul className="text-sm">{hits?.map((h, i) => <li key={i}><button className="flex w-full gap-2 py-1 text-left hover:text-primary" onClick={() => setSel(h.path)}><Search className="mt-0.5 size-3.5 shrink-0" /><span className="truncate">{h.path}{h.line ? `:${h.line}` : ''} <span className="text-muted-foreground">{h.text}</span></span></button></li>)}</ul>
          ) : tree.length === 0 ? <Empty>Carpeta vacía</Empty> : (
            <ul className="max-h-[28rem] overflow-y-auto text-sm">
              {tree.map((e) => (
                <li key={e.path} className="group flex items-center gap-2 py-0.5" style={{ paddingLeft: `${(e.path.split('/').length - 1) * 14}px` }}>
                  {e.is_dir ? <Folder className="size-4 text-accent" /> : <File className="size-4 text-muted-foreground" />}
                  <button disabled={e.is_dir} className={`flex-1 truncate text-left ${sel === e.path ? 'text-primary' : ''}`} onClick={() => setSel(e.path)}>{e.path.split('/').pop()}</button>
                  <button aria-label={`Renombrar ${e.path}`} onClick={async () => { const to = prompt('Nueva ruta', e.path); if (to && to !== e.path) { await act.run(() => api(`/projects/${id}/rename`, { body: { from: e.path, to } })); reload() } }}><Pencil className="size-3.5 text-muted-foreground" /></button>
                  <button aria-label={`Eliminar ${e.path}`} onClick={async () => { if (!confirm(`¿Eliminar ${e.path}?`)) return; await act.run(() => api(`/projects/${id}/file?path=${p(e.path)}`, { method: 'DELETE' })); if (sel === e.path) setSel(null); reload() }}><Trash2 className="size-3.5 text-muted-foreground" /></button>
                </li>
              ))}
            </ul>
          )}
        </Card>
        <Card title={sel ?? 'Vista previa'}>
          {sel && file ? <pre className="max-h-[28rem] overflow-auto whitespace-pre-wrap text-xs">{file.content}</pre> : <p className="text-sm text-muted-foreground">Selecciona un archivo de texto (TXT, CSV, JSON, Markdown, código).</p>}
        </Card>
      </div>
    </Page>
  )
}
