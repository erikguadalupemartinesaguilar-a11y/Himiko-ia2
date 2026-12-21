'use client'

import { useMemo, useState } from 'react'
import { Check, ChevronDown, Loader2, Search, Sparkles, X } from 'lucide-react'
import { api, refresh } from '@/lib/api'
import { isSelectable, modelKey, type Model } from '../kit'

export const AUTO = 'auto'

export function modelLabel(key: string, models: Model[]) {
  if (key === AUTO) return 'Automático'
  const m = models.find((x) => modelKey(x) === key)
  return m ? m.name : 'Modelo'
}

/** Selector en una hoja inferior: Automático arriba, favoritos y luego el resto agrupado por proveedor. */
export function ModelPicker({ models, value, onChange, onManage }: {
  models: Model[]; value: string; onChange: (k: string) => void; onManage: () => void
}) {
  const [open, setOpen] = useState(false)
  const [loading, setLoading] = useState(false)
  const [discoveryErrors, setDiscoveryErrors] = useState<string[]>([])
  const [q, setQ] = useState('')
  const selectable = useMemo(() => models.filter(isSelectable), [models])
  const filtered = useMemo(() => selectable.filter((m) => `${m.provider} ${m.name}`.toLowerCase().includes(q.toLowerCase())), [selectable, q])
  const groups = useMemo(() => {
    const g = new Map<string, Model[]>()
    for (const m of filtered) g.set(m.provider, [...(g.get(m.provider) ?? []), m])
    return [...g.entries()]
  }, [filtered])
  const pick = (k: string) => { onChange(k); setOpen(false); setQ('') }
  // Al abrir: refresca la lista y descubre catálogos de proveedores configurados que aún no tienen modelos.
  const openPicker = () => {
    setOpen(true)
    setLoading(true)
    void (async () => {
      try {
        const result = await api<{ errors?: string[] }>('/models/discover', { method: 'POST', body: {} })
        setDiscoveryErrors(result.errors ?? [])
      } catch (e) {
        setDiscoveryErrors([e instanceof Error ? e.message : 'No se pudo consultar el catálogo de proveedores.'])
      }
      try { await refresh('/models') } finally { setLoading(false) }
    })()
  }

  return (
    <>
      <button type="button" onClick={openPicker} aria-haspopup="dialog"
        className="inline-flex max-w-[60vw] items-center gap-1.5 rounded-full border border-border bg-card px-3 py-1.5 text-sm font-medium transition-colors hover:bg-secondary">
        {value === AUTO && <Sparkles className="size-3.5 text-primary" aria-hidden />}
        <span className="truncate">{modelLabel(value, models)}</span>
        <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
      </button>
      {open && (
        <div className="fixed inset-0 z-50 flex items-end justify-center bg-black/50 sm:items-center" onMouseDown={(e) => { if (e.target === e.currentTarget) setOpen(false) }}>
          <div role="dialog" aria-modal="true" aria-label="Elegir modelo" className="msg-in flex max-h-[80dvh] w-full max-w-md flex-col rounded-t-3xl border border-border bg-card p-4 shadow-xl sm:rounded-3xl">
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-base font-semibold">Elegir modelo</h2>
              <button aria-label="Cerrar" onClick={() => setOpen(false)} className="rounded-full p-1.5 hover:bg-secondary"><X className="size-4" /></button>
            </div>
            <button onClick={() => pick(AUTO)} className={`flex items-center gap-3 rounded-xl border px-3 py-2.5 text-left transition-colors hover:bg-secondary ${value === AUTO ? 'border-primary' : 'border-border'}`}>
              <Sparkles className="size-5 text-primary" aria-hidden />
              <span className="flex-1"><span className="block text-sm font-medium">Automático</span><span className="block text-xs text-muted-foreground">HIMIKO descubre, prueba y elige el mejor modelo disponible; prefiere gratuitos o locales.</span></span>
              {value === AUTO && <Check className="size-4 text-primary" aria-hidden />}
            </button>
            {selectable.length > 6 && (
              <label className="relative mt-3 block">
                <Search className="absolute left-3 top-2.5 size-4 text-muted-foreground" aria-hidden />
                <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar modelo…" aria-label="Buscar modelo"
                  className="w-full rounded-lg border border-input bg-background py-2 pl-9 pr-3 text-sm focus-visible:outline-2 focus-visible:outline-ring" />
              </label>
            )}
            <div className="mt-3 min-h-0 flex-1 overflow-y-auto">
              {discoveryErrors.length > 0 && (
                <div role="status" className="mb-2 rounded-xl border border-destructive/40 bg-destructive/5 p-3 text-xs text-destructive">
                  <p className="font-medium">No se pudieron descubrir algunos catálogos:</p>
                  {discoveryErrors.map((error) => <p key={error} className="mt-1 break-words">{error}</p>)}
                </div>
              )}
              {loading && selectable.length === 0 && (
                <p className="flex items-center gap-2 rounded-xl border border-dashed border-border p-4 text-sm text-muted-foreground"><Loader2 className="size-4 animate-spin" aria-hidden />Buscando modelos en los proveedores configurados…</p>
              )}
              {!loading && selectable.length === 0 && (
                <p className="rounded-xl border border-dashed border-border p-4 text-sm text-muted-foreground">
                  No hay modelos en el catálogo. Conecta un proveedor, añade su clave y pulsa «Escanear modelos»; los modelos de pago o de precio desconocido se pueden usar manualmente aquí, pero AUTO solo los elegirá si lo autorizas.
                </p>
              )}
              {groups.map(([provider, list]) => (
                <section key={provider} className="mb-3">
                  <h3 className="px-1 pb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">{provider}</h3>
                  <ul>
                    {list.map((m) => (
                      <li key={m.id}>
                        <button onClick={() => pick(modelKey(m))} className="flex w-full items-center gap-2 rounded-lg px-2 py-2 text-left text-sm transition-colors hover:bg-secondary">
                          <span className="flex-1 truncate">{m.name}</span>
                          {m.local && <span className="rounded-full bg-secondary px-2 py-0.5 text-xs text-muted-foreground">local</span>}
                          {m.is_free && <span className="rounded-full bg-accent/15 px-2 py-0.5 text-xs text-accent">gratis</span>}
                          {m.available === null && <span className="rounded-full bg-secondary px-2 py-0.5 text-xs text-muted-foreground">sin probar</span>}
                          {value === modelKey(m) && <Check className="size-4 text-primary" aria-hidden />}
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
            </div>
            <button onClick={() => { setOpen(false); onManage() }} className="mt-2 rounded-xl bg-secondary px-3 py-2.5 text-sm font-medium hover:bg-secondary/70">Conexiones y modelos…</button>
          </div>
        </div>
      )}
    </>
  )
}
