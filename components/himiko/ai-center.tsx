'use client'

import { useState } from 'react'
import { RefreshCw, RotateCcw, Unlock } from 'lucide-react'
import { api, refresh, useApi } from '@/lib/api'
import { AGENT_STATE_LABEL, Btn, Card, Empty, Notice, Page, useAction, type AgentState } from './kit'
import { Bar } from './tools'

type Reservation = { agent_key: string; owner_kind: string; owner_id: string; label: string; acquired_at: number; heartbeat_at: number; recovered: boolean }
type AgentView = { agent_key: string; state: AgentState; reason: string | null; until_epoch: number | null; reservation: Reservation | null }
type Usage = { requests: number; tokens_in: number; tokens_out: number }
type UsageRow = { provider_id: string; model: string; basis: 'local' | 'provider'; requests: number; tokens_in: number; tokens_out: number; updated_at: string }
type QuotaRow = { provider_id: string; reported: boolean; remaining_tokens: number | null; limit_tokens: number | null; remaining_requests: number | null; limit_requests: number | null; reset_at: string | null; last_status: number | null; last_error: string | null; updated_at: string }
type ProviderStat = {
  id: string; name: string; key_required: boolean; custom: boolean; keys: number; active_keys: number
  models: number; available: number; busy: number; limited: number; blocked: number
  usage_local: Usage; usage_provider: Usage
}
type TeamRun = { id: string; task: string; status: string; provider: string | null; model: string | null; current_step: number; error: string | null; updated_at: string }
type Center = {
  agents: AgentView[]; reservations: Reservation[]; providers: ProviderStat[]; usage: UsageRow[]; quota: QuotaRow[]; team_runs: TeamRun[]
  totals: {
    agents: number; available: number; busy: number; limited: number; blocked: number; recovered_reservations: number
    usage_local: Usage; usage_provider: Usage
  }
}

const n = (v: number) => v.toLocaleString('es-ES')
const when = (s: string) => s.replace('T', ' ').replace('Z', '').slice(0, 19)
const STATE_STYLE: Record<AgentState, string> = {
  available: 'bg-accent/15 text-accent',
  busy: 'bg-secondary text-foreground',
  limited: 'bg-destructive/15 text-destructive',
  blocked: 'bg-destructive/20 text-destructive',
}

function UsagePair({ label, u }: { label: string; u: Usage }) {
  return (
    <div className="rounded-lg border border-border p-3">
      <p className="text-xs font-medium text-muted-foreground">{label}</p>
      <p className="mt-1 text-lg font-semibold">{n(u.requests)} <span className="text-xs font-normal text-muted-foreground">solicitudes</span></p>
      <p className="text-xs text-muted-foreground">Entrada {n(u.tokens_in)} · Salida {n(u.tokens_out)} tokens</p>
    </div>
  )
}

export function AiCenter({ onBack }: { onBack: () => void }) {
  const { data, error } = useApi<Center>('/ai-center')
  const act = useAction()
  const [confirmRecovered, setConfirmRecovered] = useState<string | null>(null)
  const reload = () => refresh('/ai-center')

  const agents = data?.agents ?? []
  const reservations = data?.reservations ?? []
  const busyValid = agents.filter((a) => a.state === 'busy').length
  const recoveredCount = reservations.filter((r) => r.recovered).length

  async function release(a: AgentView) {
    const recovered = !!a.reservation?.recovered
    if (recovered && confirmRecovered !== a.agent_key) {
      setConfirmRecovered(a.agent_key)
      return
    }
    const r = await act.run(() => api<{ released: boolean }>('/agents/release', { body: { agent_key: a.agent_key, force: recovered } }), recovered ? 'Reserva recuperada liberada' : 'Agente liberado')
    if (r) { setConfirmRecovered(null); reload() }
  }

  return (
    <div className="flex h-full flex-col">
      <Bar title="Centro de IA" onBack={onBack} />
      <div className="min-h-0 flex-1 overflow-y-auto p-4 md:p-8">
        <Page title="Centro de IA" subtitle="Estado único de todos los modelos y su disponibilidad. Lo que HIMIKO estima y lo que el proveedor informa se muestran siempre por separado; las cuotas solo aparecen si el proveedor las envía."
          actions={<Btn variant="ghost" busy={act.busy} onClick={() => reload()}><RefreshCw className="size-4" />Actualizar</Btn>}>
          <Notice error={error ? 'No se pudo cargar el Centro de IA.' : act.error} ok={act.ok} />
          {error && <Notice error={String(error.message ?? error)} />}
          {!data ? <Empty>Cargando estado de los agentes…</Empty> : (
            <>
              <Card title="Resumen">
                <div className="grid grid-cols-2 gap-2 text-sm md:grid-cols-5">
                  {([
                    ['Modelos', data.totals.agents], ['Disponibles', data.totals.available], ['Ocupados', busyValid],
                    ['Limitados', data.totals.limited], ['Bloqueados', data.totals.blocked],
                  ] as const).map(([label, v]) => (
                    <div key={label} className="rounded-lg border border-border p-3">
                      <p className="text-xs text-muted-foreground">{label}</p><p className="text-xl font-semibold">{n(v)}</p>
                    </div>
                  ))}
                </div>
                <div className="mt-3 grid gap-2 md:grid-cols-2">
                  <UsagePair label="Uso local (estimado por HIMIKO; no es facturación del proveedor)" u={data.totals.usage_local} />
                  <UsagePair label="Uso informado por el proveedor (solo cuando lo envía)" u={data.totals.usage_provider} />
                </div>
                {recoveredCount > 0 && (
                  <div className="mt-3 flex flex-wrap items-center gap-3 rounded-lg border border-destructive/50 bg-destructive/10 p-3 text-sm">
                    <p className="flex-1 text-destructive">Hay {recoveredCount} reserva(s) de una ejecución anterior que quedaron ocupando modelos. Confírmalas abajo para liberarlas.</p>
                    <Btn variant="danger" busy={act.busy} onClick={async () => { const r = await act.run(() => api<{ cleared: number }>('/agents/reset', { body: {} }), 'Reservas recuperadas liberadas'); if (r) reload() }}>
                      <RotateCcw className="size-4" />Liberar todas las recuperadas
                    </Btn>
                  </div>
                )}
              </Card>

              <Card title={`Agentes (${agents.length})`}>
                {agents.length === 0 ? <Empty>No hay modelos registrados. Conecta un proveedor y escanea sus modelos.</Empty> : (
                  <ul className="flex flex-col gap-2">
                    {agents.map((a) => (
                      <li key={a.agent_key} className="flex flex-wrap items-center gap-2 rounded-lg border border-border p-3 text-sm">
                        <span className={`rounded px-2 py-0.5 text-xs font-medium ${STATE_STYLE[a.state]}`}>{AGENT_STATE_LABEL[a.state]}</span>
                        <span className="font-mono text-xs">{a.agent_key}</span>
                        <span className="min-w-0 flex-1 text-xs text-muted-foreground">
                          {a.reservation ? `Reservado por ${a.reservation.label} (${a.reservation.owner_kind}${a.reservation.recovered ? ', recuperada tras reinicio' : ''})` : ''}
                          {a.reason ? `${a.reservation ? ' · ' : ''}${a.reason}` : ''}
                          {a.until_epoch ? ` · hasta ${new Date(a.until_epoch * 1000).toLocaleTimeString('es-ES')}` : ''}
                        </span>
                        {a.reservation && (
                          <Btn variant={confirmRecovered === a.agent_key ? 'danger' : 'ghost'} busy={act.busy} onClick={() => void release(a)}>
                            <Unlock className="size-4" />{confirmRecovered === a.agent_key ? 'Confirmar liberación' : 'Liberar'}
                          </Btn>
                        )}
                        {(a.state === 'limited' || a.state === 'blocked') && (
                          <Btn variant="ghost" busy={act.busy} onClick={async () => { const r = await act.run(() => api('/agents/clear', { body: { agent_key: a.agent_key } }), 'Estado del proveedor limpiado'); if (r) reload() }}>
                            Reintentar
                          </Btn>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </Card>

              <Card title="Proveedores">
                {data.providers.length === 0 ? <Empty>No hay proveedores configurados.</Empty> : (
                  <div className="overflow-x-auto rounded-lg border border-border">
                    <table className="w-full text-left text-sm">
                      <thead className="bg-secondary text-xs text-muted-foreground">
                        <tr>
                          <th className="p-2">Proveedor</th><th className="p-2">Claves</th><th className="p-2">Modelos</th>
                          <th className="p-2">Disp. / Ocup. / Lím. / Bloq.</th><th className="p-2">Uso local</th><th className="p-2">Uso proveedor</th><th className="p-2">Cuota informada</th>
                        </tr>
                      </thead>
                      <tbody>
                        {data.providers.map((p) => {
                          const q = data.quota.find((x) => x.provider_id === p.id)
                          return (
                            <tr key={p.id} className="border-t border-border align-top">
                              <td className="p-2 font-medium">{p.name}{p.custom ? ' (personalizado)' : ''}</td>
                              <td className="p-2 text-xs">{p.active_keys}/{p.keys} activas</td>
                              <td className="p-2">{p.models}</td>
                              <td className="p-2 text-xs">{p.available} / {p.busy} / {p.limited} / {p.blocked}</td>
                              <td className="p-2 text-xs">{n(p.usage_local.requests)} sol. · {n(p.usage_local.tokens_in)}↓ {n(p.usage_local.tokens_out)}↑</td>
                              <td className="p-2 text-xs">{n(p.usage_provider.requests)} sol. · {n(p.usage_provider.tokens_in)}↓ {n(p.usage_provider.tokens_out)}↑</td>
                              <td className="p-2 text-xs">
                                {q?.reported
                                  ? `Restan ${q.remaining_tokens != null ? `${n(q.remaining_tokens)} tokens` : '—'}${q.remaining_requests != null ? ` · ${n(q.remaining_requests)} solicitudes` : ''}${q.reset_at ? ` · reinicio ${when(q.reset_at)}` : ''}`
                                  : 'No informada por el proveedor'}
                                {q?.last_error && <span className="block text-destructive">{q.last_error}</span>}
                              </td>
                            </tr>
                          )
                        })}
                      </tbody>
                    </table>
                  </div>
                )}
              </Card>

              <Card title="Historial de uso">
                {data.usage.length === 0 ? <Empty>Todavía no hay consumo registrado.</Empty> : (
                  <div className="overflow-x-auto rounded-lg border border-border">
                    <table className="w-full text-left text-sm">
                      <thead className="bg-secondary text-xs text-muted-foreground">
                        <tr><th className="p-2">Proveedor</th><th className="p-2">Modelo</th><th className="p-2">Base</th><th className="p-2">Solicitudes</th><th className="p-2">Entrada</th><th className="p-2">Salida</th><th className="p-2">Actualizado</th></tr>
                      </thead>
                      <tbody>
                        {data.usage.map((u) => (
                          <tr key={`${u.provider_id}/${u.model}/${u.basis}`} className="border-t border-border">
                            <td className="p-2">{u.provider_id}</td><td className="p-2 font-mono text-xs">{u.model}</td>
                            <td className="p-2 text-xs">{u.basis === 'provider' ? 'Informado por el proveedor' : 'Local (estimado)'}</td>
                            <td className="p-2">{n(u.requests)}</td><td className="p-2">{n(u.tokens_in)}</td><td className="p-2">{n(u.tokens_out)}</td>
                            <td className="p-2 text-xs text-muted-foreground">{when(u.updated_at)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </Card>

              <Card title="Ejecuciones del equipo">
                {data.team_runs.length === 0 ? <Empty>No hay ejecuciones del equipo todavía.</Empty> : (
                  <ul className="flex flex-col gap-2 text-sm">
                    {data.team_runs.map((r) => (
                      <li key={r.id} className="rounded-lg border border-border p-3">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="rounded bg-secondary px-2 py-0.5 text-xs">{r.status === 'completed' ? 'Completada' : r.status === 'failed' ? 'Con error' : r.status === 'cancelled' ? 'Cancelada' : 'En curso'}</span>
                          <span className="min-w-0 flex-1 truncate">{r.task}</span>
                          <span className="font-mono text-xs text-muted-foreground">{r.provider && r.model ? `${r.provider}/${r.model}` : '—'}</span>
                        </div>
                        <p className="mt-1 text-xs text-muted-foreground">Paso {r.current_step} · {when(r.updated_at)} · id {r.id}</p>
                        {r.error && <p className="mt-1 text-xs text-destructive">{r.error}</p>}
                      </li>
                    ))}
                  </ul>
                )}
              </Card>
            </>
          )}
        </Page>
      </div>
    </div>
  )
}
