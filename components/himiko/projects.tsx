'use client'

import { useState } from 'react'
import { GitBranch, GitCommit, Trash2 } from 'lucide-react'
import { api, downloadFile, refresh, uploadBinary, useApi } from '@/lib/api'
import { Btn, Card, Empty, inputCls, Model, ModelSelect, Notice, Page, splitKey, useAction, useProject } from './kit'

type Project = { id: string; name: string; description: string; language: string }
type Git = { initialized: boolean; status?: { path: string; state: string }[]; log?: { id: string; message: string }[]; branches?: string[]; diff?: string }

export function Projects() {
  const { data: projects = [] } = useApi<Project[]>('/projects')
  const { id: current, set } = useProject()
  const act = useAction()
  const [form, setForm] = useState({ name: '', description: '', language: 'rust' })
  const reload = () => Promise.all([refresh('/projects'), refresh('/stats')])

  return (
    <Page title="Projects" subtitle="Cada proyecto es una carpeta aislada: las herramientas nunca salen de ella.">
      <Card title="Nuevo proyecto">
        <form className="grid gap-3 md:grid-cols-4" onSubmit={async (e) => {
          e.preventDefault()
          const p = await act.run(() => api<Project>('/projects', { body: form }), 'Proyecto creado')
          if (p) { set(p.id); setForm({ name: '', description: '', language: 'rust' }); reload() }
        }}>
          <input required aria-label="Nombre" placeholder="Nombre" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} className={inputCls} />
          <input aria-label="Descripción" placeholder="Descripción" value={form.description} onChange={(e) => setForm({ ...form, description: e.target.value })} className={inputCls} />
          <select aria-label="Lenguaje" value={form.language} onChange={(e) => setForm({ ...form, language: e.target.value })} className={inputCls}>
            {['rust', 'kotlin', 'java', 'typescript', 'javascript', 'python', 'c', 'cpp', 'go', 'html', 'css', 'json', 'markdown'].map((l) => <option key={l}>{l}</option>)}
          </select>
          <Btn type="submit" busy={act.busy}>Crear</Btn>
        </form>
        <div className="mt-3"><Notice error={act.error} ok={act.ok} /></div>
      </Card>

      {projects.length === 0 ? <Empty>No hay proyectos todavía.</Empty> : (
        <ul className="grid gap-3 md:grid-cols-2">
          {projects.map((p) => (
            <li key={p.id} className={`rounded-lg border bg-card p-4 ${current === p.id ? 'border-primary' : 'border-border'}`}>
              <div className="flex items-start gap-2">
                <div className="min-w-0 flex-1"><p className="font-medium">{p.name}</p><p className="truncate text-xs text-muted-foreground">{p.language} · {p.description || 'sin descripción'}</p></div>
                {current === p.id ? <span className="rounded bg-primary px-2 py-0.5 text-xs text-primary-foreground">Activo</span> : <Btn variant="ghost" onClick={() => set(p.id)}>Abrir</Btn>}
              </div>
              <div className="mt-3 flex flex-wrap gap-2">
                <button type="button" className="rounded-md border border-border px-3 py-1.5 text-xs hover:bg-secondary" onClick={() => act.run(() => downloadFile(`/projects/${p.id}/export`, `${p.name}.zip`), 'ZIP exportado')}>Exportar ZIP</button>
                <label className="cursor-pointer rounded-md border border-border px-3 py-1.5 text-xs hover:bg-secondary">Importar ZIP
                  <input type="file" accept=".zip" className="sr-only" onChange={async (e) => {
                    const f = e.target.files?.[0]; if (!f) return
                    await act.run(async () => uploadBinary(`/projects/${p.id}/import`, await f.arrayBuffer()), 'ZIP importado')
                    refresh(`/projects/${p.id}/tree`); e.target.value = ''
                  }} />
                </label>
                <Btn variant="danger" className="ml-auto px-2 py-1.5 text-xs" onClick={async () => {
                  if (!confirm(`¿Eliminar "${p.name}" y todos sus archivos? No se puede deshacer.`)) return
                  await act.run(() => api(`/projects/${p.id}`, { method: 'DELETE' })); if (current === p.id) set(null); reload()
                }}><Trash2 className="size-3.5" />Eliminar</Btn>
              </div>
            </li>
          ))}
        </ul>
      )}
      {current && <ProjectWorkspace id={current} />}
      {current && <GitPanel id={current} />}
    </Page>
  )
}

type Task = {
  id: string; title: string; instruction: string; status: string; provider: string | null; model: string | null
  plan: string | null; base_checkpoint: string | null; result: string | null; error: string | null; updated_at: string
  changes_json: string | null
}
type ProposedChange = { path: string; content: string | null }
function taskChanges(t: Task): ProposedChange[] {
  try {
    const parsed: unknown = JSON.parse(t.changes_json ?? '[]')
    return Array.isArray(parsed)
      ? parsed.filter((c): c is ProposedChange => !!c && typeof c === 'object' && typeof (c as ProposedChange).path === 'string')
      : []
  } catch {
    return []
  }
}
type Checkpoint = { id: string; label: string; summary: string; created_at: string }
type TestResult = {
  ran: boolean; detected?: boolean; command?: string | null; ok?: boolean; exit_code?: number | null
  stdout?: string; stderr?: string; timed_out?: boolean; truncated?: boolean; message?: string
}
type Autopilot = { goal: string; status: string; cursor: number; last_task: string | null; updated_at: string }

const TASK_STATUS: Record<string, string> = { proposed: 'Propuesta pendiente', applied: 'Aplicada', rejected: 'Rechazada', failed: 'Fallida' }

function TestOutput({ r }: { r: TestResult }) {
  if (!r.ran) return <p className="text-xs text-muted-foreground">{r.message ?? 'No se ejecutaron pruebas.'}</p>
  return (
    <div className="mt-2 rounded-md border border-border p-2 text-xs">
      <p className={r.ok ? 'text-accent' : 'text-destructive'}>
        {r.ok ? 'Pruebas superadas' : r.timed_out ? 'Las pruebas agotaron el tiempo' : `Las pruebas fallaron (código ${r.exit_code ?? '—'})`}
        {' · '}<code>{r.command}</code>{r.detected ? ' (detectado automáticamente)' : ''}
      </p>
      {r.stdout && <pre className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap">{r.stdout}</pre>}
      {r.stderr && <pre className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap text-destructive">{r.stderr}</pre>}
    </div>
  )
}

function ProjectWorkspace({ id }: { id: string }) {
  const { data: tasks = [] } = useApi<Task[]>(`/projects/${id}/tasks`)
  const { data: checkpoints = [] } = useApi<Checkpoint[]>(`/projects/${id}/checkpoints`)
  const { data: autoData } = useApi<{ autopilot: Autopilot | null }>(`/projects/${id}/autopilot`)
  const { data: tree = [] } = useApi<{ path: string; is_dir: boolean }[]>(`/projects/${id}/tree`)
  const { data: models = [] } = useApi<Model[]>('/models')
  const taskAct = useAction()
  const testAct = useAction()
  const cpAct = useAction()
  const autoAct = useAction()
  const [instruction, setInstruction] = useState('')
  const [title, setTitle] = useState('')
  const [model, setModel] = useState('')
  const [mode, setMode] = useState('auto')
  const [allowPaid, setAllowPaid] = useState(false)
  const [consent, setConsent] = useState(false)
  const [share, setShare] = useState<string[]>([])
  const [diff, setDiff] = useState<string | null>(null)
  const [deleteConsent, setDeleteConsent] = useState<Record<string, boolean>>({})
  const [switched, setSwitched] = useState<string | null>(null)
  const [taskTests, setTaskTests] = useState<TestResult | null>(null)
  const [testResult, setTestResult] = useState<TestResult | null>(null)
  const [autoTests, setAutoTests] = useState<TestResult | null>(null)
  const [testCmd, setTestCmd] = useState('')
  const [cpLabel, setCpLabel] = useState('')
  const [goal, setGoal] = useState('')
  const [autoConsent, setAutoConsent] = useState(false)
  const [autoApply, setAutoApply] = useState(false)
  const [autoRunTests, setAutoRunTests] = useState(true)
  const [autoAllowDelete, setAutoAllowDelete] = useState(false)
  const [autoMsg, setAutoMsg] = useState<string | null>(null)
  const autopilot = autoData?.autopilot ?? null
  const files = tree.filter((e) => !e.is_dir)

  const reloadTasks = () => Promise.all([refresh(`/projects/${id}/tasks`), refresh(`/projects/${id}/autopilot`)])
  const reloadAll = () => Promise.all([reloadTasks(), refresh(`/projects/${id}/checkpoints`), refresh(`/projects/${id}/tree`), refresh(`/projects/${id}/git`)])

  async function createTask() {
    const sel = model ? splitKey(model) : { provider: undefined, model: undefined }
    const r = await taskAct.run(() => api<{ task: Task; diff: string; switched_from: string | null; done: boolean; changes: { path: string; content: string | null }[] }>(`/projects/${id}/tasks`, {
      body: {
        title: title.trim() || undefined, instruction, provider: sel.provider, model: sel.model,
        mode, allow_paid: allowPaid, share_files: share, consent,
      },
    }))
    if (!r) return
    setDiff(r.diff); setSwitched(r.switched_from)
    setInstruction(''); setTitle(''); setShare([]); setConsent(false)
    if (r.done && r.changes.length === 0) setDiff('El modelo indicó que la tarea ya está completada y no propuso cambios.')
    await reloadTasks()
  }

  async function applyTask(t: Task, deletions: string[]) {
    const question = deletions.length > 0
      ? `¿Aplicar los cambios propuestos de «${t.title}»?\n\nSe eliminarán ${deletions.length} archivo(s):\n${deletions.join('\n')}\n\nSe guardará un checkpoint antes de tocar los archivos.`
      : `¿Aplicar los cambios propuestos de «${t.title}»? Se guardará un checkpoint antes de tocar los archivos.`
    if (!confirm(question)) return
    const r = await taskAct.run(() => api<{ checkpoint: Checkpoint; tests: TestResult | null }>(`/projects/${id}/tasks/${t.id}/apply`, { body: { approved: true, run_tests: true, allow_delete: deletions.length > 0 } }), 'Cambios aplicados')
    if (r) {
      setTaskTests(r.tests ?? null); setDiff(null)
      setDeleteConsent((prev) => { const next = { ...prev }; delete next[t.id]; return next })
      await reloadAll()
    }
  }

  async function rejectTask(t: Task) {
    if (!confirm(`¿Rechazar la propuesta «${t.title}»? No se modificará ningún archivo.`)) return
    const r = await taskAct.run(() => api(`/projects/${id}/tasks/${t.id}/reject`, { body: { reason: 'Rechazada por el usuario' } }), 'Propuesta rechazada')
    if (r) {
      setDeleteConsent((prev) => { const next = { ...prev }; delete next[t.id]; return next })
      await reloadTasks()
    }
  }

  async function continueAutopilot() {
    const r = await autoAct.run(() => api<{
      done: boolean; applied?: boolean; needs_approval?: boolean; summary?: string; task?: Task
      tests?: TestResult | null; diff?: string; switched_from?: string | null
    }>(`/projects/${id}/autopilot/continue`, {
      body: { consent: autoConsent, auto_apply: autoApply, allow_delete: autoAllowDelete, run_tests: autoRunTests },
    }))
    if (!r) return
    setDiff(r.diff ?? null); setSwitched(r.switched_from ?? null); setAutoTests(r.tests ?? null)
    setAutoMsg(r.done ? `Autopilot completado: ${r.summary ?? 'objetivo cumplido'}` : r.applied ? `Paso aplicado y comprobado por el autopilot (${r.task?.title ?? ''}).` : `Nueva propuesta pendiente de tu aprobación (${r.task?.title ?? ''}).`)
    await reloadAll()
  }

  return (
    <>
      <Card title="Tareas del proyecto (lenguaje natural)">
        <p className="mb-3 text-xs text-muted-foreground">Describe qué quieres cambiar o crear. El modelo propone archivos completos y un diff; nada se escribe hasta que lo apruebas. Se envía el árbol del proyecto y el contenido de los archivos que marques.</p>
        <div className="grid gap-3 md:grid-cols-2">
          <input aria-label="Título de la tarea" placeholder="Título (opcional)" value={title} onChange={(e) => setTitle(e.target.value)} className={inputCls} />
          <div className="grid grid-cols-2 gap-2">
            <ModelSelect label="Modelo (vacío = Auto)" models={models} value={model} onChange={setModel} />
            <label className="flex flex-col gap-1 text-xs text-muted-foreground">Modo Auto
              <select value={mode} onChange={(e) => setMode(e.target.value)} className={inputCls}>
                <option value="auto">Auto</option><option value="free">FREE ONLY</option><option value="fast">Más rápido</option><option value="quality">Mejor calidad</option><option value="coding">Programación</option><option value="reasoning">Razonamiento</option>
              </select>
            </label>
          </div>
        </div>
        <textarea required aria-label="Instrucción" rows={3} placeholder="Ej.: Añade una función que valide correos y sus pruebas…" value={instruction} onChange={(e) => setInstruction(e.target.value)} className={`${inputCls} mt-3`} />
        {files.length > 0 && (
          <details className="mt-2 rounded-md border border-border p-2 text-sm">
            <summary className="cursor-pointer text-xs text-muted-foreground">Archivos cuyo contenido se enviará al modelo ({share.length} seleccionados)</summary>
            <ul className="mt-2 grid max-h-40 gap-1 overflow-y-auto md:grid-cols-2">
              {files.map((f) => (
                <li key={f.path}>
                  <label className="flex items-center gap-2 text-xs">
                    <input type="checkbox" checked={share.includes(f.path)} onChange={(e) => setShare((s) => (e.target.checked ? [...s, f.path] : s.filter((x) => x !== f.path)))} />
                    <span className="truncate font-mono">{f.path}</span>
                  </label>
                </li>
              ))}
            </ul>
          </details>
        )}
        <div className="mt-3 flex flex-col gap-2 text-sm">
          <label className="flex items-start gap-2">
            <input type="checkbox" className="mt-0.5 size-4" checked={consent} onChange={(e) => setConsent(e.target.checked)} />
            <span>Autorizo enviar el árbol del proyecto y el contenido de los archivos marcados al proveedor de IA elegido.</span>
          </label>
          <label className="flex items-center gap-2"><input type="checkbox" checked={allowPaid} onChange={(e) => setAllowPaid(e.target.checked)} />Permitir modelos de pago en modo Auto</label>
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-3">
          <Btn busy={taskAct.busy} disabled={!instruction.trim() || !consent} onClick={() => void createTask()}>Proponer cambios</Btn>
          {switched && <span className="text-xs text-muted-foreground">Se usó un modelo de respaldo en lugar de {switched.split('/')[1] ?? switched}.</span>}
        </div>
        <div className="mt-3"><Notice error={taskAct.error} ok={taskAct.ok} /></div>
        {diff && <pre className="mt-3 max-h-64 overflow-auto rounded-md bg-background p-3 text-xs">{diff}</pre>}
        {taskTests && <TestOutput r={taskTests} />}
        {tasks.length > 0 && (
          <ul className="mt-4 flex flex-col gap-2">
            {tasks.map((t) => {
              const deletions = taskChanges(t).filter((c) => c.content === null).map((c) => c.path)
              const needsDeleteConsent = t.status === 'proposed' && deletions.length > 0
              const deleteChecked = Boolean(deleteConsent[t.id])
              return (
              <li key={t.id} className="rounded-lg border border-border p-3 text-sm">
                <div className="flex flex-wrap items-center gap-2">
                  <span className={`rounded px-2 py-0.5 text-xs ${t.status === 'applied' ? 'bg-accent/15 text-accent' : t.status === 'rejected' || t.status === 'failed' ? 'bg-destructive/15 text-destructive' : 'bg-secondary'}`}>
                    {TASK_STATUS[t.status] ?? t.status}
                  </span>
                  <span className="min-w-0 flex-1 truncate font-medium">{t.title}</span>
                  {t.provider && <span className="font-mono text-xs text-muted-foreground">{t.provider}/{t.model}</span>}
                </div>
                {t.plan && <p className="mt-1 whitespace-pre-wrap text-xs text-muted-foreground">{t.plan}</p>}
                {t.error && <p className="mt-1 text-xs text-destructive">{t.error}</p>}
                {t.status === 'proposed' && needsDeleteConsent && (
                  <div className="mt-2 rounded-md border border-destructive/50 p-2 text-xs">
                    <p className="font-medium text-destructive">Esta propuesta elimina {deletions.length} archivo(s):</p>
                    <ul className="mt-1 max-h-32 list-disc overflow-y-auto pl-5 font-mono">
                      {deletions.map((p) => <li key={p}>{p}</li>)}
                    </ul>
                    <label className="mt-2 flex items-start gap-2">
                      <input type="checkbox" className="mt-0.5 size-4" checked={deleteChecked} onChange={(e) => setDeleteConsent((prev) => ({ ...prev, [t.id]: e.target.checked }))} />
                      <span>Confirmo que autorizo eliminar estos archivos al aplicar la propuesta.</span>
                    </label>
                  </div>
                )}
                {t.status === 'proposed' && (
                  <div className="mt-2 flex flex-wrap gap-2">
                    <Btn busy={taskAct.busy} disabled={needsDeleteConsent && !deleteChecked} onClick={() => void applyTask(t, deletions)}>Aprobar y aplicar</Btn>
                    <Btn variant="ghost" busy={taskAct.busy} onClick={() => void rejectTask(t)}>Rechazar</Btn>
                  </div>
                )}
              </li>
              )
            })}
          </ul>
        )}
      </Card>

      <Card title="Checkpoints">
        <p className="mb-3 text-xs text-muted-foreground">Cada aplicación y el autopilot guardan un punto de restauración. Restaurar guarda antes el estado actual como checkpoint de seguridad y elimina los archivos creados después.</p>
        <form className="flex flex-wrap gap-2" onSubmit={async (e) => {
          e.preventDefault()
          const r = await cpAct.run(() => api(`/projects/${id}/checkpoints`, { body: { label: cpLabel.trim() || 'Punto manual' } }), 'Checkpoint creado')
          if (r) { setCpLabel(''); await reloadAll() }
        }}>
          <input aria-label="Etiqueta del checkpoint" placeholder="Etiqueta (p. ej. antes de refactorizar)" value={cpLabel} onChange={(e) => setCpLabel(e.target.value)} className={`${inputCls} max-w-72`} />
          <Btn type="submit" variant="ghost" busy={cpAct.busy}>Crear checkpoint</Btn>
        </form>
        <div className="mt-2"><Notice error={cpAct.error} ok={cpAct.ok} /></div>
        {checkpoints.length === 0 ? <p className="mt-2 text-xs text-muted-foreground">Todavía no hay checkpoints.</p> : (
          <ul className="mt-3 flex flex-col gap-2">
            {checkpoints.map((c) => (
              <li key={c.id} className="flex flex-wrap items-center gap-2 rounded-lg border border-border p-2 text-sm">
                <span className="min-w-0 flex-1"><span className="font-medium">{c.label}</span>{c.summary && <span className="block text-xs text-muted-foreground">{c.summary}</span>}<span className="block text-xs text-muted-foreground">{c.created_at.replace('T', ' ').slice(0, 19)}</span></span>
                <Btn variant="ghost" busy={cpAct.busy} onClick={async () => {
                  if (!confirm(`¿Restaurar el proyecto al checkpoint «${c.label}»? Los archivos creados después se eliminarán.`)) return
                  const r = await cpAct.run(() => api<{ removed: string[] }>(`/projects/${id}/checkpoints/${c.id}/restore`, { body: {} }), 'Checkpoint restaurado')
                  if (r) await reloadAll()
                }}>Restaurar</Btn>
              </li>
            ))}
          </ul>
        )}
      </Card>

      <Card title="Pruebas del proyecto">
        <p className="mb-3 text-xs text-muted-foreground">Ejecuta las pruebas con un comando permitido. Si lo dejas vacío se detecta según el proyecto (Cargo.toml, gradlew, package.json o pyproject.toml).</p>
        <form className="flex flex-wrap gap-2" onSubmit={async (e) => {
          e.preventDefault()
          const r = await testAct.run(() => api<TestResult>(`/projects/${id}/tests`, { body: { command: testCmd.trim() || undefined } }))
          if (r) setTestResult(r)
        }}>
          <input aria-label="Comando de pruebas" placeholder="Comando (vacío = detectar)" value={testCmd} onChange={(e) => setTestCmd(e.target.value)} className={`${inputCls} max-w-72`} />
          <Btn type="submit" busy={testAct.busy}>Ejecutar pruebas</Btn>
        </form>
        <div className="mt-2"><Notice error={testAct.error} /></div>
        {testResult && <TestOutput r={testResult} />}
      </Card>

      <Card title="Autopilot">
        <p className="mb-3 text-xs text-muted-foreground">Repite ciclos de «proponer → aplicar → probar» hacia un objetivo. Cada paso guarda checkpoint y nunca repite una tarea ya aplicada.</p>
        <form className="flex flex-wrap gap-2" onSubmit={async (e) => {
          e.preventDefault()
          const r = await autoAct.run(() => api(`/projects/${id}/autopilot`, { body: { goal } }), 'Autopilot configurado')
          if (r) { setGoal(''); await reloadTasks() }
        }}>
          <input aria-label="Objetivo del autopilot" placeholder="Objetivo (p. ej. añadir autenticación con pruebas)" value={goal} onChange={(e) => setGoal(e.target.value)} className={`${inputCls} flex-1`} />
          <Btn type="submit" variant="ghost" busy={autoAct.busy}>Definir objetivo</Btn>
        </form>
        <div className="mt-2"><Notice error={autoAct.error} ok={autoAct.ok} /></div>
        {autopilot && (
          <div className="mt-3 flex flex-col gap-2 rounded-lg border border-border p-3 text-sm">
            <p><span className="font-medium">Objetivo:</span> {autopilot.goal}</p>
            <p className="text-xs text-muted-foreground">Estado: {autopilot.status === 'active' ? 'Activo' : autopilot.status === 'paused' ? 'Pausado' : autopilot.status === 'completed' ? 'Completado' : autopilot.status} · Iteraciones: {autopilot.cursor}{autopilot.last_task ? ` · Última tarea: ${autopilot.last_task}` : ''}</p>
            {autopilot.status !== 'completed' && (
              <>
                <label className="flex items-start gap-2"><input type="checkbox" className="mt-0.5 size-4" checked={autoConsent} onChange={(e) => setAutoConsent(e.target.checked)} /><span>Autorizo enviar el contexto del proyecto al proveedor de IA en cada iteración.</span></label>
                <label className="flex items-center gap-2"><input type="checkbox" checked={autoApply} onChange={(e) => setAutoApply(e.target.checked)} />Aplicar automáticamente los cambios propuestos</label>
                <label className="flex items-center gap-2"><input type="checkbox" checked={autoRunTests} onChange={(e) => setAutoRunTests(e.target.checked)} />Ejecutar pruebas después de aplicar</label>
                <label className="flex items-center gap-2 text-destructive"><input type="checkbox" checked={autoAllowDelete} onChange={(e) => setAutoAllowDelete(e.target.checked)} />Permitir que el autopilot elimine archivos</label>
                <div className="flex flex-wrap gap-2">
                  <Btn busy={autoAct.busy} disabled={!autoConsent} onClick={() => void continueAutopilot()}>Continuar autopilot</Btn>
                  <Btn variant="ghost" busy={autoAct.busy} onClick={async () => { const r = await autoAct.run(() => api(`/projects/${id}/autopilot`, { method: 'DELETE' }), 'Autopilot eliminado'); if (r) { setAutoMsg(null); await reloadTasks() } }}>Eliminar autopilot</Btn>
                </div>
              </>
            )}
            {autoMsg && <p role="status" className="text-xs text-muted-foreground">{autoMsg}</p>}
            {switched && <p className="text-xs text-muted-foreground">Se usó un modelo de respaldo en lugar de {switched.split('/')[1] ?? switched}.</p>}
            {diff && <pre className="max-h-64 overflow-auto rounded-md bg-background p-3 text-xs">{diff}</pre>}
            {autoTests && <TestOutput r={autoTests} />}
          </div>
        )}
      </Card>
    </>
  )
}

function GitPanel({ id }: { id: string }) {
  const { data: git } = useApi<Git>(`/projects/${id}/git`)
  const act = useAction()
  const [msg, setMsg] = useState('')
  const [branch, setBranch] = useState('')
  const reload = () => refresh(`/projects/${id}/git`)
  if (!git) return null
  return (
    <Card title="Git local">
      <Notice error={act.error} ok={act.ok} />
      {!git.initialized ? (
        <Btn busy={act.busy} onClick={async () => { await act.run(() => api(`/projects/${id}/git/init`, { method: 'POST', body: {} })); reload() }}>Inicializar repositorio</Btn>
      ) : (
        <div className="flex flex-col gap-4">
          <form className="flex flex-wrap gap-2" onSubmit={async (e) => { e.preventDefault(); const r = await act.run(() => api(`/projects/${id}/git/commit`, { body: { message: msg } }), 'Commit creado'); if (r) { setMsg(''); reload() } }}>
            <input required aria-label="Mensaje del commit" placeholder="Mensaje del commit" value={msg} onChange={(e) => setMsg(e.target.value)} className={`${inputCls} flex-1`} />
            <Btn type="submit" busy={act.busy}><GitCommit className="size-4" />Commit de todo</Btn>
          </form>
          <div className="grid gap-4 md:grid-cols-2">
            <div>
              <h4 className="mb-1 text-xs text-muted-foreground">Cambios ({git.status?.length ?? 0})</h4>
              <ul className="max-h-40 overflow-y-auto font-mono text-xs">{git.status?.map((s) => <li key={s.path}>{s.state} {s.path}</li>)}</ul>
              <h4 className="mb-1 mt-3 text-xs text-muted-foreground">Ramas</h4>
              <ul className="flex flex-wrap gap-2 text-xs">{git.branches?.map((b) => <li key={b}><button className="flex items-center gap-1 rounded border border-border px-2 py-1 hover:bg-secondary" onClick={async () => { await act.run(() => api(`/projects/${id}/git/checkout`, { body: { name: b } })); reload() }}><GitBranch className="size-3" />{b}</button></li>)}</ul>
              <form className="mt-2 flex gap-2" onSubmit={async (e) => { e.preventDefault(); const r = await act.run(() => api(`/projects/${id}/git/branch`, { body: { name: branch } }), 'Rama creada'); if (r) { setBranch(''); reload() } }}>
                <input required aria-label="Nueva rama" placeholder="nueva-rama" value={branch} onChange={(e) => setBranch(e.target.value)} className={inputCls} /><Btn type="submit" variant="ghost">Crear</Btn>
              </form>
            </div>
            <div>
              <h4 className="mb-1 text-xs text-muted-foreground">Historial</h4>
              <ul className="max-h-48 overflow-y-auto text-xs">{git.log?.map((l) => <li key={l.id} className="truncate"><code className="text-muted-foreground">{l.id.slice(0, 7)}</code> {l.message}</li>)}</ul>
            </div>
          </div>
          {git.diff && <pre className="max-h-64 overflow-auto rounded-md bg-background p-3 text-xs">{git.diff}</pre>}
        </div>
      )}
    </Card>
  )
}
