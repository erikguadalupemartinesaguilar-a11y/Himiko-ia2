'use client'

import { useState } from 'react'
import { CheckCircle2, Trash2, XCircle } from 'lucide-react'
import { api, refresh, useApi } from '@/lib/api'
import { Btn, Card, Empty, inputCls, Notice, Page, useAction } from './kit'

type Provider = { id: string; name: string; base_url: string; protocol: string; key_required: boolean; custom: boolean; keys: number; active_keys: number }
type Key = { id: string; provider: string; label: string; masked: string; active: boolean; last_checked_at: string | null }

export function ApiManager() {
  const { data: providers = [] } = useApi<Provider[]>('/providers')
  const { data: keys = [] } = useApi<Key[]>('/keys')
  const add = useAction()
  const act = useAction()
  const [provider, setProvider] = useState('')
  const [label, setLabel] = useState('')
  const [key, setKey] = useState('')
  const [custom, setCustom] = useState({ id: '', name: '', base_url: '', protocol: 'openai' })

  const reload = () => Promise.all([refresh('/keys'), refresh('/providers'), refresh('/stats')])

  return (
    <Page title="API Manager" subtitle="Las claves se cifran con AES-256-GCM en el núcleo Rust y nunca vuelven a mostrarse completas.">
      <Card title="Añadir clave">
        <form
          className="grid gap-3 md:grid-cols-4"
          onSubmit={async (e) => {
            e.preventDefault()
            const r = await add.run(() => api('/keys', { body: { provider, label, key } }), 'Clave guardada. Pulsa Validar para comprobarla.')
            if (r) { setKey(''); setLabel(''); reload() }
          }}
        >
          <select required aria-label="Proveedor" value={provider} onChange={(e) => setProvider(e.target.value)} className={inputCls}>
            <option value="">Proveedor…</option>
            {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
          <input aria-label="Etiqueta" placeholder="Etiqueta (opcional)" value={label} onChange={(e) => setLabel(e.target.value)} className={inputCls} />
          <input aria-label="API Key" type="password" autoComplete="off" required placeholder="API Key" value={key} onChange={(e) => setKey(e.target.value)} className={inputCls} />
          <Btn type="submit" busy={add.busy}>Guardar clave</Btn>
        </form>
        <div className="mt-3"><Notice error={add.error} ok={add.ok} /></div>
      </Card>

      <Card title="Claves configuradas">
        <Notice error={act.error} ok={act.ok} />
        {keys.length === 0 ? <Empty>Aún no hay claves. Ollama funciona sin clave si lo ejecutas en este equipo.</Empty> : (
          <ul className="mt-2 divide-y divide-border">
            {keys.map((k) => (
              <li key={k.id} className="flex flex-wrap items-center gap-3 py-2 text-sm">
                {k.active ? <CheckCircle2 className="size-4 text-accent" aria-label="Activa" /> : <XCircle className="size-4 text-destructive" aria-label="Inactiva" />}
                <span className="font-medium">{k.provider}</span>
                <span className="text-muted-foreground">{k.label}</span>
                <code className="text-xs text-muted-foreground">{k.masked}</code>
                <span className="ml-auto flex gap-2">
                  <Btn variant="ghost" busy={act.busy} onClick={async () => {
                    const r = await act.run(() => api(`/keys/${k.id}/check`, { method: 'POST', body: {} }))
                    if (r) { act.setError(r.valid ? null : `El proveedor rechazó la clave (HTTP ${r.status})`); reload() }
                  }}>Validar</Btn>
                  <Btn variant="danger" aria-label={`Eliminar clave ${k.label}`} onClick={async () => {
                    if (!confirm(`¿Eliminar la clave "${k.label}" de ${k.provider}? No se puede deshacer.`)) return
                    await act.run(() => api(`/keys/${k.id}`, { method: 'DELETE' })); reload()
                  }}><Trash2 className="size-4" /></Btn>
                </span>
              </li>
            ))}
          </ul>
        )}
      </Card>

      <Card title="Proveedores">
        <ul className="grid gap-2 md:grid-cols-2">
          {providers.map((p) => (
            <li key={p.id} className="flex items-center gap-2 rounded-md border border-border px-3 py-2 text-sm">
              <span className="flex-1">{p.name}{p.custom && <span className="ml-2 text-xs text-accent">propio</span>}</span>
              <span className="text-xs text-muted-foreground">{p.active_keys}/{p.keys} claves activas{!p.key_required && ' · sin clave'}</span>
              {p.custom && <button aria-label={`Quitar ${p.name}`} onClick={async () => { await api(`/providers/custom/${p.id}`, { method: 'DELETE' }); reload() }}><Trash2 className="size-4 text-muted-foreground" /></button>}
            </li>
          ))}
        </ul>
      </Card>

      <Card title="Proveedor personalizado (compatible con OpenAI, Anthropic o Gemini)">
        <form className="grid gap-3 md:grid-cols-5" onSubmit={async (e) => {
          e.preventDefault()
          const r = await act.run(() => api('/providers/custom', { body: custom }), 'Proveedor añadido')
          if (r) { setCustom({ id: '', name: '', base_url: '', protocol: 'openai' }); reload() }
        }}>
          <input required aria-label="ID" placeholder="id (a-z, 0-9, -)" value={custom.id} onChange={(e) => setCustom({ ...custom, id: e.target.value })} className={inputCls} />
          <input required aria-label="Nombre" placeholder="Nombre" value={custom.name} onChange={(e) => setCustom({ ...custom, name: e.target.value })} className={inputCls} />
          <input required aria-label="URL base" placeholder="https://host/v1" value={custom.base_url} onChange={(e) => setCustom({ ...custom, base_url: e.target.value })} className={inputCls} />
          <select aria-label="Protocolo" value={custom.protocol} onChange={(e) => setCustom({ ...custom, protocol: e.target.value })} className={inputCls}>
            <option value="openai">OpenAI</option><option value="anthropic">Anthropic</option><option value="gemini">Gemini</option>
          </select>
          <Btn type="submit" variant="ghost">Añadir</Btn>
        </form>
      </Card>
    </Page>
  )
}
