'use client'

import { createContext, useContext, useState, type ReactNode } from 'react'
import { Loader2 } from 'lucide-react'
import { cn } from '@/lib/utils'
import { errMsg } from '@/lib/api'

export const inputCls =
  'w-full rounded-md border border-input bg-background px-3 py-2 text-sm placeholder:text-muted-foreground focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-50'

export function Page({ title, subtitle, children, actions }: { title: string; subtitle?: string; children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="mx-auto flex max-w-5xl flex-col gap-6">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-balance text-2xl font-semibold">{title}</h2>
          {subtitle && <p className="mt-1 text-pretty text-sm text-muted-foreground">{subtitle}</p>}
        </div>
        {actions}
      </div>
      {children}
    </div>
  )
}

export function Card({ title, children, className }: { title?: string; children: ReactNode; className?: string }) {
  return (
    <section className={cn('rounded-lg border border-border bg-card p-4', className)}>
      {title && <h3 className="mb-3 text-sm font-medium text-muted-foreground">{title}</h3>}
      {children}
    </section>
  )
}

export function Btn({ busy, variant = 'primary', className, children, ...p }: React.ButtonHTMLAttributes<HTMLButtonElement> & { busy?: boolean; variant?: 'primary' | 'ghost' | 'danger' }) {
  return (
    <button
      {...p}
      disabled={p.disabled || busy}
      className={cn(
        'inline-flex items-center justify-center gap-2 rounded-md px-3 py-2 text-sm font-medium transition-colors disabled:opacity-50',
        variant === 'primary' && 'bg-primary text-primary-foreground hover:bg-primary/90',
        variant === 'ghost' && 'border border-border bg-secondary text-foreground hover:bg-secondary/70',
        variant === 'danger' && 'border border-destructive/60 text-destructive hover:bg-destructive/10',
        className,
      )}
    >
      {busy && <Loader2 className="size-4 animate-spin" aria-hidden />}
      {children}
    </button>
  )
}

export function Notice({ error, ok }: { error?: string | null; ok?: string | null }) {
  if (!error && !ok) return null
  return (
    <p role={error ? 'alert' : 'status'} className={cn('rounded-md border px-3 py-2 text-sm', error ? 'border-destructive/60 text-destructive' : 'border-accent/50 text-accent')}>
      {error ?? ok}
    </p>
  )
}

export function Empty({ children }: { children: ReactNode }) {
  return <p className="rounded-md border border-dashed border-border p-6 text-center text-sm text-muted-foreground">{children}</p>
}

/** Ejecuta una acción async mostrando carga y error. */
export function useAction() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [ok, setOk] = useState<string | null>(null)
  async function run<T>(fn: () => Promise<T>, success?: string): Promise<T | undefined> {
    setBusy(true); setError(null); setOk(null)
    try { const r = await fn(); if (success) setOk(success); return r } catch (e) { setError(errMsg(e)); return undefined } finally { setBusy(false) }
  }
  return { busy, error, ok, run, setError }
}

export const ProjectCtx = createContext<{ id: string | null; set: (id: string | null) => void }>({ id: null, set: () => {} })
export const useProject = () => useContext(ProjectCtx)

export function NeedProject() {
  return <Empty>Selecciona o crea un proyecto en la pantalla Projects para usar esta función.</Empty>
}

export type AgentState = 'available' | 'busy' | 'limited' | 'blocked'
export type PriceKind = 'free' | 'free_limited' | 'free_trial' | 'paid' | 'unknown'
export type AccessKind = 'local' | 'free' | 'free_trial' | 'paid' | 'unknown'
export type Model = {
  id: string; provider: string; name: string; is_free: boolean | null; available: boolean | null
  favorite: boolean; latency_ms: number | null; capabilities: string[]
  price_kind?: PriceKind; pricing_basis?: string | null; limits_note?: string | null
  requires_subscription?: boolean; source?: string | null; agent_state?: AgentState
  agent_reason?: string | null; usable?: boolean; selectable?: boolean
  access_kind?: AccessKind; local?: boolean; protocol?: string
  last_checked_at?: string | null; last_error?: string | null
  externally_routable?: boolean; routing_note?: string | null
}
export const modelKey = (m: Pick<Model, 'provider' | 'name'>) => `${m.provider}\u0000${m.name}`
/** Solo es utilizable si el núcleo lo marca como tal (verificado, agente libre y proveedor con clave activa). */
export const isUsable = (m: Model) =>
  m.usable !== undefined ? m.usable : m.available === true && (m.agent_state ?? 'available') === 'available'
/** Se puede elegir en el selector: existe en el catálogo y no está confirmado como no disponible ni bloqueado. */
export const isSelectable = (m: Model) =>
  m.selectable !== undefined ? m.selectable : m.available !== false && (m.agent_state ?? 'available') !== 'blocked'

export const AGENT_STATE_LABEL: Record<AgentState, string> = {
  available: 'Disponible', busy: 'Ocupado', limited: 'Limitado', blocked: 'Bloqueado',
}
export function priceLabel(m: Pick<Model, 'price_kind' | 'is_free' | 'local' | 'access_kind'>) {
  if (m.local || m.access_kind === 'local') return 'Local (en este dispositivo)'
  switch (m.price_kind) {
    case 'free': return 'Gratis (confirmado por el proveedor)'
    case 'free_limited': return 'Gratis con límites no detallados'
    case 'free_trial': return 'Prueba gratuita'
    case 'paid': return 'De pago'
    default: return m.is_free === true ? 'Gratis' : m.is_free === false ? 'De pago' : 'Precio desconocido'
  }
}

export function accessLabel(m: Pick<Model, 'access_kind' | 'price_kind' | 'is_free' | 'local'>) {
  switch (m.access_kind) {
    case 'local': return 'Local'
    case 'free': return 'Gratuito'
    case 'free_trial': return 'Prueba gratuita'
    case 'paid': return 'De pago'
    default: return priceLabel(m)
  }
}

export function ModelSelect({ models, value, onChange, label = 'Modelo', onlyUsable = true, emptyLabel }: { models: Model[]; value: string; onChange: (v: string) => void; label?: string; onlyUsable?: boolean; emptyLabel?: string }) {
  const list = onlyUsable ? models.filter(isSelectable) : models
  return (
    <label className="flex flex-col gap-1 text-xs text-muted-foreground">
      {label}
      <select value={value} onChange={(e) => onChange(e.target.value)} className={inputCls} disabled={list.length === 0}>
        <option value="">{list.length === 0 ? 'No hay modelos en el catálogo; conecta y escanea un proveedor' : (emptyLabel ?? 'Elegir modelo…')}</option>
        {list.map((m) => (
          <option key={m.id} value={modelKey(m)}>
            {m.provider} / {m.name}{m.local || m.access_kind === 'local' ? ' (local)' : m.is_free ? ' (gratis)' : m.available === null ? ' (sin probar)' : ''}
          </option>
        ))}
      </select>
    </label>
  )
}
export const splitKey = (k: string) => { const [provider, model] = k.split('\u0000'); return { provider, model } }
