'use client'

import { useState } from 'react'
import { Play, Plus, Trash2 } from 'lucide-react'
import { api, refresh, useApi } from '@/lib/api'
import { Btn, Card, Empty, inputCls, Model, ModelSelect, Notice, Page, splitKey, useAction } from './kit'

type Agent = { name: string; role: string; model: string }
type SavedAgent = { name: string; role: string; provider?: string; model?: string }
type Step = {
  agent: string; role: string; text?: string; latency_ms?: number; error?: number; message?: string
  provider?: string; model?: string; run_id?: string; switched_from?: string | null
}
type SavedRun = {
  id: string; task: string; status: string; provider?: string | null; model?: string | null
  current_step: number; error?: string | null; created_at: string; updated_at: string
  steps?: Step[]; agents?: SavedAgent[] | null; allow_paid?: boolean | null
}

const PRESET: Agent[] = [
  { name: 'Planificador', role: 'Divide la tarea en pasos claros', model: '' },
  { name: 'Ejecutor', role: 'Resuelve la tarea siguiendo el plan', model: '' },
  { name: 'Revisor', role: 'Revisa errores y mejora el resultado final', model: '' },
]

const toAgent = (a: SavedAgent): Agent => ({
  name: a.name, role: a.role, model: a.provider && a.model ? `${a.provider}\u0000${a.model}` : '',
})
const toSavedAgent = (a: Agent): SavedAgent => (a.model ? { name: a.name, role: a.role, ...splitKey(a.model) } : { name: a.name, role: a.role, provider: '', model: '' })

const STATUS_LABEL: Record<string, string> = {
  completed: 'Completado', failed: 'Fallido', running: 'En pausa', cancelled: 'Cancelado',
}

export function AiTeam() {
  const { data: models = [] } = useApi<Model[]>('/models')
  const { data: runs = [] } = useApi<SavedRun[]>('/team/runs')
  const [agents, setAgents] = useState<Agent[]>(PRESET)
  const [task, setTask] = useState('')
  const [allowPaid, setAllowPaid] = useState(false)
  const [steps, setSteps] = useState<Step[]>([])
  const [runId, setRunId] = useState<string | null>(null)
  const act = useAction()
  const set = (i: number, p: Partial<Agent>) => setAgents((a) => a.map((x, j) => (j === i ? { ...x, ...p } : x)))
  const failed = steps.some((s) => s.error !== undefined)
  const activeRun = runs.find((r) => r.id === runId)
  const resumeAvailable = !!runId && (failed || activeRun?.status === 'failed' || activeRun?.status === 'running')

  const run = async (resume: boolean) => {
    const r = await act.run(() => api<Step[]>('/team', {
      body: { task, agents: agents.map(toSavedAgent), allow_paid: allowPaid, run_id: resume ? runId : null },
    }))
    if (r) {
      setSteps(r)
      setRunId(r.find((s) => s.run_id)?.run_id ?? (resume ? runId : null))
      await refresh('/team/runs')
    }
  }

  const applyRun = (r: SavedRun) => {
    const saved = r.agents ?? []
    setTask(r.task)
    setAgents(saved.length ? saved.map(toAgent) : PRESET)
    setAllowPaid(Boolean(r.allow_paid))
    setSteps(r.steps ?? [])
    setRunId(r.id)
  }

  const resumeSaved = async (r: SavedRun) => {
    applyRun(r)
    const saved = (r.agents ?? []).length ? (r.agents ?? []) : PRESET.map(toSavedAgent)
    const res = await act.run(() => api<Step[]>('/team', {
      body: { task: r.task, agents: saved, allow_paid: Boolean(r.allow_paid), run_id: r.id },
    }))
    if (res) {
      setSteps(res)
      await refresh('/team/runs')
    }
  }

  return (
    <Page title="AI Team" subtitle="Equipo secuencial: cada agente recibe la tarea y el trabajo de los anteriores. Si dejas el modelo vacío, el núcleo elige automáticamente un modelo verificado según el rol; los modelos de pago solo se usan si lo autorizas. Cada paso se guarda como checkpoint.">
      <Card title="Agentes">
        <ul className="flex flex-col gap-3">
          {agents.map((a, i) => (
            <li key={i} className="grid items-end gap-2 md:grid-cols-[10rem_1fr_16rem_auto]">
              <input aria-label="Nombre" value={a.name} onChange={(e) => set(i, { name: e.target.value })} className={inputCls} />
              <input aria-label="Rol" value={a.role} onChange={(e) => set(i, { role: e.target.value })} className={inputCls} />
              <ModelSelect label="" models={models} value={a.model} onChange={(v) => set(i, { model: v })} emptyLabel="Automático (según el rol)" />
              <Btn variant="ghost" aria-label="Quitar agente" onClick={() => setAgents(agents.filter((_, j) => j !== i))}><Trash2 className="size-4" /></Btn>
            </li>
          ))}
        </ul>
        {agents.length < 6 && <Btn variant="ghost" className="mt-3" onClick={() => setAgents([...agents, { name: `Agente ${agents.length + 1}`, role: '', model: '' }])}><Plus className="size-4" />Añadir agente</Btn>}
        <label className="mt-3 flex items-center gap-2 text-sm">
          <input type="checkbox" checked={allowPaid} onChange={(e) => setAllowPaid(e.target.checked)} />
          Permitir modelos de pago como respaldo (si no se marca, solo se usan modelos gratuitos)
        </label>
      </Card>
      <form className="flex flex-col gap-3" onSubmit={(e) => { e.preventDefault(); void run(resumeAvailable) }}>
        <textarea required aria-label="Tarea" rows={3} value={task} onChange={(e) => setTask(e.target.value)} placeholder="Describe la tarea del equipo…" className={inputCls} />
        <div className="flex flex-wrap items-center gap-3">
          <Btn type="submit" busy={act.busy} disabled={agents.length === 0 || agents.some((a) => !a.name.trim())}>
            {resumeAvailable ? <><Play className="size-4" />Reanudar equipo desde el paso fallido</> : 'Ejecutar equipo'}
          </Btn>
          {runId && <span className="font-mono text-xs text-muted-foreground">ID de ejecución: {runId}</span>}
        </div>
      </form>
      <Notice error={act.error} />
      {steps.map((s, i) => (
        <Card key={i} title={`${i + 1}. ${s.agent} — ${s.role}${s.latency_ms ? ` · ${s.latency_ms} ms` : ''}`}>
          {(s.provider || s.model) && <p className="mb-1 font-mono text-xs text-muted-foreground">{s.provider}/{s.model}</p>}
          {s.switched_from && <p className="mb-1 text-xs text-muted-foreground">Se cambió de {s.switched_from} a {s.provider}/{s.model} porque el primero estaba ocupado o falló.</p>}
          {s.error !== undefined
            ? <p className="text-sm text-destructive">El agente falló (HTTP {s.error}{s.message ? `: ${s.message}` : ''}); el equipo se detuvo en este paso.</p>
            : <p className="whitespace-pre-wrap text-sm leading-relaxed">{s.text}</p>}
        </Card>
      ))}
      <Card title="Ejecuciones guardadas">
        {runs.length === 0
          ? <Empty>Todavía no hay ejecuciones guardadas.</Empty>
          : (
            <ul className="flex flex-col gap-3">
              {runs.slice(0, 10).map((r) => {
                const completed = r.status === 'completed'
                const done = r.steps?.filter((s) => s.text).length ?? 0
                return (
                  <li key={r.id} className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-border p-3">
                    <div className="min-w-0">
                      <p className="truncate text-sm">{r.task}</p>
                      <p className="mt-1 text-xs text-muted-foreground">
                        {STATUS_LABEL[r.status] ?? r.status} · {done} paso(s) completado(s) · {r.updated_at}
                        {r.allow_paid ? ' · pago autorizado' : ' · solo gratis'}
                        {r.error ? ` · ${r.error}` : ''}
                      </p>
                    </div>
                    {completed
                      ? <Btn variant="ghost" onClick={() => applyRun(r)}>Ver resultado</Btn>
                      : <Btn variant="ghost" busy={act.busy} onClick={() => { void resumeSaved(r) }}><Play className="size-4" />Reanudar</Btn>}
                  </li>
                )
              })}
            </ul>
          )}
      </Card>
    </Page>
  )
}
