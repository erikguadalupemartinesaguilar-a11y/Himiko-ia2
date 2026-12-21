'use client'

import { useState } from 'react'
import { Star } from 'lucide-react'
import { api, refresh, useApi } from '@/lib/api'
import { accessLabel, AGENT_STATE_LABEL, Btn, Card, Empty, inputCls, Model, Notice, Page, priceLabel, useAction } from './kit'

type Provider = { id: string; name: string; keys: number; key_required: boolean; active_keys: number }
type Filter = 'all' | 'free' | 'local' | 'paid' | 'unknown' | 'fav' | 'ok'

const isFreeKind = (m: Model) => m.access_kind === 'free' || m.access_kind === 'free_trial' || m.price_kind === 'free' || m.price_kind === 'free_limited' || m.price_kind === 'free_trial'
const isLocalKind = (m: Model) => m.local === true || m.access_kind === 'local'
const isUnknownKind = (m: Model) => m.access_kind === 'unknown' || (!m.access_kind && (!m.price_kind || m.price_kind === 'unknown'))

export function ModelScanner() {
  const { data: providers = [] } = useApi<Provider[]>('/providers')
  const { data: models = [] } = useApi<Model[]>('/models')
  const scan = useAction()
  const check = useAction()
  const add = useAction()
  const [provider, setProvider] = useState('')
  const [newModel, setNewModel] = useState('')
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState<Filter>('all')

  const shown = models.filter((m) => {
    const match = m.name.toLowerCase().includes(q.toLowerCase()) || m.provider.toLowerCase().includes(q.toLowerCase())
    if (!match) return false
    if (filter === 'all') return true
    if (filter === 'free') return isFreeKind(m)
    if (filter === 'local') return isLocalKind(m)
    if (filter === 'paid') return m.access_kind === 'paid' || m.price_kind === 'paid'
    if (filter === 'unknown') return isUnknownKind(m)
    if (filter === 'fav') return m.favorite
    return m.usable === true
  })
  const reload = () => Promise.all([refresh('/models'), refresh('/stats'), refresh('/ai-center')])
  const usableProviders = providers.filter((p) => p.active_keys > 0 || !p.key_required)

  return (
    <Page title="Model Scanner" subtitle="Catálogo unificado de modelos locales y de proveedores. El acceso se clasifica como local, gratuito (solo si el catálogo del proveedor lo confirma), prueba gratuita, de pago o desconocido; nunca se supone gratis por el nombre. Cada prueba real envía una petición mínima al modelo.">
      <Card title="Escanear catálogo de un proveedor">
        <div className="flex flex-wrap items-end gap-3">
          <label className="flex flex-col gap-1 text-xs text-muted-foreground">Proveedor
            <select value={provider} onChange={(e) => setProvider(e.target.value)} className={inputCls}>
              <option value="">Elegir…</option>
              {usableProviders.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
          <Btn busy={scan.busy} disabled={!provider} onClick={async () => { const r = await scan.run(() => api('/models/scan', { body: { provider } })); if (r) reload() }}>Escanear modelos</Btn>
          <input aria-label="Buscar modelo" placeholder="Buscar…" value={q} onChange={(e) => setQ(e.target.value)} className={`${inputCls} max-w-56`} />
          <select aria-label="Filtro" value={filter} onChange={(e) => setFilter(e.target.value as Filter)} className={`${inputCls} max-w-48`}>
            <option value="all">Todos</option><option value="free">Gratuitos o prueba</option><option value="local">Locales</option>
            <option value="paid">De pago</option><option value="unknown">Acceso desconocido</option><option value="fav">Favoritos</option><option value="ok">Listos para usar</option>
          </select>
        </div>
        <div className="mt-3 flex flex-col gap-2"><Notice error={scan.error} /><Notice error={check.error} /></div>
      </Card>

      <Card title="Añadir y escanear un modelo concreto">
        <p className="mb-3 text-xs text-muted-foreground">Comprueba que el modelo existe, que el endpoint responde y que admite una petición real de chat antes de registrarlo en el catálogo. Si falla, queda registrado con el motivo del fallo y no se ofrece como listo.</p>
        <form className="flex flex-wrap items-end gap-3" onSubmit={async (e) => {
          e.preventDefault()
          const r = await add.run(() => api('/models/add', { body: { provider, model: newModel } }), 'Modelo verificado y registrado en el catálogo.')
          if (r) setNewModel('')
          reload()
        }}>
          <label className="flex flex-col gap-1 text-xs text-muted-foreground">Proveedor
            <select required value={provider} onChange={(e) => setProvider(e.target.value)} className={inputCls}>
              <option value="">Elegir…</option>
              {usableProviders.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
          <label className="flex min-w-56 flex-1 flex-col gap-1 text-xs text-muted-foreground">ID exacto del modelo
            <input required value={newModel} onChange={(e) => setNewModel(e.target.value)} placeholder="p. ej. gpt-4o-mini" className={inputCls} />
          </label>
          <Btn type="submit" busy={add.busy} disabled={!provider || !newModel.trim()}>Añadir y escanear</Btn>
        </form>
        <div className="mt-3"><Notice error={add.error} ok={add.ok} /></div>
      </Card>

      {shown.length === 0 ? <Empty>No hay modelos con este filtro. Conecta un proveedor, añade su clave en API Manager y pulsa «Escanear modelos»; también puedes añadir y escanear un modelo concreto arriba.</Empty> : (
        <div className="overflow-x-auto rounded-lg border border-border">
          <table className="w-full text-left text-sm">
            <thead className="bg-secondary text-xs text-muted-foreground">
              <tr><th className="p-2">Fav.</th><th className="p-2">Proveedor</th><th className="p-2">Modelo</th><th className="p-2">Acceso / precio</th><th className="p-2">Capacidades</th><th className="p-2">Disponibilidad</th><th className="p-2">Agente</th><th className="p-2"><span className="sr-only">Acciones</span></th></tr>
            </thead>
            <tbody>
              {shown.map((m) => (
                <tr key={m.id} className="border-t border-border align-top">
                  <td className="p-2"><button aria-label={m.favorite ? 'Quitar de favoritos' : 'Marcar favorito'} onClick={async () => { await api('/models/favorite', { body: { id: m.id } }); reload() }}><Star className={`size-4 ${m.favorite ? 'fill-accent text-accent' : 'text-muted-foreground'}`} /></button></td>
                  <td className="p-2">
                    <span>{m.provider}</span>
                    {m.local && <span className="block text-[11px] text-accent">local</span>}
                    {m.source && <span className="block text-[11px] text-muted-foreground">{m.source}</span>}
                  </td>
                  <td className="p-2 font-mono text-xs">{m.name}</td>
                  <td className="p-2 text-xs">
                    <span className="font-medium">{accessLabel(m)}</span>
                    <span className="block text-muted-foreground">{priceLabel(m)}</span>
                    {m.requires_subscription && <span className="block text-destructive">Requiere suscripción</span>}
                    {m.pricing_basis && <span className="block text-muted-foreground">{m.pricing_basis}</span>}
                    {m.limits_note && <span className="block text-muted-foreground">{m.limits_note}</span>}
                  </td>
                  <td className="p-2 text-xs text-muted-foreground">{m.capabilities.join(', ') || '—'}</td>
                  <td className="p-2 text-xs">
                    <span>{m.available === null ? 'Sin probar' : m.available ? `Verificado${m.latency_ms ? ` · ${m.latency_ms} ms` : ''}` : 'No disponible'}</span>
                    {m.last_checked_at && <span className="block text-muted-foreground">Última comprobación: {m.last_checked_at}</span>}
                    {m.last_error && <span className="block max-w-64 text-destructive">{m.last_error}</span>}
                    {m.routing_note && <span className="block max-w-64 text-amber-600">{m.routing_note}</span>}
                  </td>
                  <td className="p-2 text-xs">
                    <span>{AGENT_STATE_LABEL[m.agent_state ?? 'available']}</span>
                    {m.agent_reason && <span className="block max-w-56 text-muted-foreground">{m.agent_reason}</span>}
                    {m.usable && <span className="block text-accent">Listo para usar</span>}
                  </td>
                  <td className="p-2 text-right"><Btn variant="ghost" busy={check.busy} onClick={async () => { await check.run(() => api('/models/check', { body: { provider: m.provider, model: m.name } })); reload() }}>Probar</Btn></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Page>
  )
}
