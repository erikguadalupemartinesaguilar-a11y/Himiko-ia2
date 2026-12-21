'use client'

import { useEffect, useState } from 'react'
import { CheckCircle2, CircleDashed } from 'lucide-react'
import { api, refresh, useApi } from '@/lib/api'
import { ApiManager } from './api-manager'
import { Btn, inputCls, type Model, Notice, useAction } from './kit'
import { Bar } from './tools'

type Provider = { id: string; name: string; base_url: string; key_required: boolean; custom: boolean; keys: number; active_keys: number }
type Key = { id: string; provider: string; active: boolean }

/** Conectar un proveedor en tres pasos: guardar la clave → probar la conexión → buscar sus modelos. */
export function ConnectionsScreen({ onBack }: { onBack: () => void }) {
  const { data: providers = [], error } = useApi<Provider[]>('/providers')
  const { data: models = [] } = useApi<Model[]>('/models')
  const { data: keys = [] } = useApi<Key[]>('/keys')
  const count = (id: string) => models.filter((m) => m.provider === id).length

  return (
    <div className="flex h-full flex-col">
      <Bar title="Conexiones y modelos" onBack={onBack} />
      <div className="min-h-0 flex-1 overflow-y-auto p-4 md:p-8">
        <div className="mx-auto flex max-w-3xl flex-col gap-4">
          <p className="text-pretty text-sm text-muted-foreground">
            Conecta uno o varios proveedores de IA. Las claves se guardan cifradas en este dispositivo y nunca se vuelven a mostrar completas.
            Ollama no necesita clave, pero debe estar en ejecución y ser accesible desde este dispositivo; para un Ollama de tu red local, añade un proveedor propio (más abajo) con su dirección y el protocolo OpenAI.
          </p>
          <OpenCodeLocalCard />
          {error && <Notice error="No se pudo contactar con el núcleo de HIMIKO. Cierra y vuelve a abrir la aplicación." />}
          <ul className="flex flex-col gap-3">
            {providers.map((p) => (
              <ProviderCard key={p.id} p={p} models={count(p.id)} keyIds={keys.filter((k) => k.provider === p.id).map((k) => k.id)} />
            ))}
          </ul>
          <details className="rounded-2xl border border-border bg-card p-4">
            <summary className="cursor-pointer text-sm font-medium">Avanzado: gestionar claves y añadir un proveedor propio</summary>
            <div className="mt-4"><ApiManager /></div>
          </details>
        </div>
      </div>
    </div>
  )
}

function OpenCodeLocalCard() {
  type LocalStatus = { installed: boolean; connected: boolean; error?: string | null; url: string; android_device?: boolean; connectivity_note?: string }
  const [url, setUrl] = useState('http://127.0.0.1:28894')
  const [password, setPassword] = useState('')
  const [status, setStatus] = useState<LocalStatus | null>(null)
  const [info, setInfo] = useState<string | null>(null)
  const connect = useAction()
  const scan = useAction()
  useEffect(() => {
    void api<LocalStatus>('/opencode-local/status').then((s) => { setStatus(s); setUrl(s.url) }).catch(() => setStatus({ installed: false, connected: false, url, error: 'No se pudo consultar el estado de OpenCode local.' }))
  }, [])
  async function refreshStatus() {
    const s = await api<LocalStatus>('/opencode-local/status')
    setStatus(s)
  }
  return <section className="rounded-2xl border border-border bg-card p-4">
    <h3 className="text-sm font-semibold">OpenCode local · API de servidor oficial</h3>
    <p className="mt-1 text-xs text-muted-foreground">Conecta con la instancia local de OpenCode (API V2); no usa Console inference. La contraseña se guarda cifrada en este dispositivo.</p>
    {status?.android_device && <p role="note" className="mt-2 rounded-xl border border-amber-500/30 bg-amber-500/5 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">{status.connectivity_note} OpenCode local solo acepta loopback y Android solo permite HTTP claro al propio dispositivo en esta integración.</p>}
    <div className="mt-3 grid gap-2 sm:grid-cols-[1fr_1fr_auto]">
      <input aria-label="Dirección del servidor OpenCode" value={url} onChange={(e) => setUrl(e.target.value)} className={inputCls} placeholder="http://127.0.0.1:28894" />
      <input aria-label="Contraseña del servidor OpenCode" type="password" autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} className={inputCls} placeholder="Contraseña (si está protegida)" />
      <Btn busy={connect.busy} onClick={async () => { const r = await connect.run(() => api<{ connected: boolean; url: string }>('/opencode-local/connect', { body: { url, password: password || undefined } })); if (r) { setPassword(''); setInfo('Conectado al servidor local de OpenCode.'); await refreshStatus(); await Promise.all([refresh('/providers'), refresh('/models')]) } }}>Conectar</Btn>
    </div>
    <div className="mt-3 flex flex-wrap items-center gap-2">
      <Btn variant="ghost" onClick={() => void refreshStatus()}>Detectar estado</Btn>
      <Btn variant="ghost" busy={scan.busy} onClick={async () => { const r = await scan.run(() => api<{ count: number }>('/opencode-local/models', { method: 'POST', body: {} })); if (r) { setInfo(`OpenCode devolvió ${r.count} modelos.`); await Promise.all([refresh('/providers'), refresh('/models')]) } }}>Descubrir modelos</Btn>
      {status && <span className="text-xs text-muted-foreground">{status.installed ? 'CLI detectado' : 'CLI no detectado'} · {status.connected ? 'servidor conectado' : status.error ?? 'servidor desconectado'}</span>}
    </div>
    <div className="mt-2 flex flex-col gap-2"><Notice error={connect.error ?? scan.error} ok={info} /></div>
  </section>
}

function ProviderCard({ p, models, keyIds }: { p: Provider; models: number; keyIds: string[] }) {
  const [open, setOpen] = useState(false)
  const [key, setKey] = useState('')
  const save = useAction()
  const test = useAction()
  const scan = useAction()
  const [info, setInfo] = useState<string | null>(null)
  const connected = p.active_keys > 0 || (!p.key_required && models > 0)
  const reload = () => Promise.all([refresh('/keys'), refresh('/providers'), refresh('/models'), refresh('/stats')])

  async function probar() {
    if (keyIds.length > 0) {
      const id = keyIds[0]
      const r = await test.run(() => api<{ valid: boolean; status: number }>(`/keys/${id}/check`, { method: 'POST', body: {} }))
      if (r) {
        if (r.valid) { test.setError(null); setInfo('Conexión correcta: el proveedor aceptó la clave.') }
        else { setInfo(null); test.setError(`El proveedor rechazó la clave (código ${r.status}). Revisa que sea correcta y que tenga saldo o cuota.`) }
        reload()
      }
    } else {
      // Sin clave (Ollama): pedir el catálogo de modelos ya prueba la conexión.
      const r = await test.run(() => api<{ count: number }>('/models/scan', { body: { provider: p.id } }))
      if (r) { test.setError(null); setInfo(`Conexión correcta: se encontraron ${r.count} modelos.`); reload() }
    }
  }

  return (
    <li className="rounded-2xl border border-border bg-card p-4">
      <div className="flex items-center gap-3">
        {connected ? <CheckCircle2 className="size-5 text-accent" aria-label="Conectado" /> : <CircleDashed className="size-5 text-muted-foreground" aria-label="Sin conectar" />}
        <div className="min-w-0 flex-1">
          <p className="text-sm font-medium">{p.name}{p.custom && <span className="ml-2 text-xs text-accent">propio</span>}</p>
          <p className="text-xs text-muted-foreground">
            {connected ? 'Conectado' : p.key_required ? 'Falta la clave API' : 'No probado'}
            {models > 0 && ` · ${models} ${models === 1 ? 'modelo' : 'modelos'}`}
          </p>
        </div>
        {p.key_required && p.keys === 0 && <Btn onClick={() => setOpen(!open)}>Conectar</Btn>}
        {(p.keys > 0 || !p.key_required) && (
          <span className="flex gap-2">
            <Btn variant="ghost" busy={test.busy} onClick={probar}>Probar</Btn>
            <Btn variant="ghost" busy={scan.busy} onClick={async () => { const r = await scan.run(() => api<{ count: number }>('/models/scan', { body: { provider: p.id } })); if (r) { scan.setError(null); setInfo(`${r.count} modelos encontrados.`); await reload() } }}>Buscar modelos</Btn>
          </span>
        )}
      </div>
      {open && p.key_required && p.keys === 0 && (
        <form className="mt-3 flex flex-col gap-2 sm:flex-row" onSubmit={async (e) => {
          e.preventDefault()
          const r = await save.run(() => api('/keys', { body: { provider: p.id, label: 'principal', key } }))
          if (r) { setKey(''); setOpen(false); await reload() }
        }}>
          <input type="password" autoComplete="off" required value={key} onChange={(e) => setKey(e.target.value)} aria-label={`Clave API de ${p.name}`} placeholder="Pega aquí tu clave API" className={inputCls} />
          <Btn type="submit" busy={save.busy}>Guardar</Btn>
        </form>
      )}
      <div className="mt-2 flex flex-col gap-2 empty:hidden">
        <Notice error={save.error} />
        <Notice error={test.error} ok={info} />
        <Notice error={scan.error} />
      </div>
    </li>
  )
}
