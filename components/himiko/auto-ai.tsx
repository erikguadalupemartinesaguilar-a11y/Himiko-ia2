'use client'

import { useState } from 'react'
import { api, refresh, useApi } from '@/lib/api'
import { Btn, Card, Empty, inputCls, Notice, Page, useAction } from './kit'

type Selected = { provider: string; model: string }
type Fallback = Selected
type Result = { selected: Selected | null }

export function AutoAi() {
  const [mode, setMode] = useState('auto')
  const [paid, setPaid] = useState(false)
  const act = useAction()
  const [result, setResult] = useState<{ selected: Selected; tested: boolean; fallbacks: Fallback[] } | null>(null)
  const { data: saved } = useApi<Result>('/auto/selected')

  return (
    <Page title="Auto AI" subtitle="Prueba modelos compatibles con HIMIKO y prioriza los locales y gratuitos confirmados. Los modelos gratuitos del catálogo OpenCode se conservan como referencia, pero OpenCode no permite llamarlos desde clientes externos. Los modelos de pago solo se usan si lo autorizas expresamente.">
      <Card>
        <div className="flex flex-wrap items-end gap-3">
          <label className="flex flex-col gap-1 text-xs text-muted-foreground">Modo
            <select value={mode} onChange={(e) => setMode(e.target.value)} className={inputCls}>
              <option value="auto">Auto</option><option value="free">FREE ONLY</option><option value="fast">Más rápido</option><option value="quality">Mejor calidad</option><option value="coding">Programación</option><option value="reasoning">Razonamiento</option>
            </select>
          </label>
          <label className="flex items-center gap-2 pb-2 text-sm"><input type="checkbox" checked={paid} onChange={(e) => setPaid(e.target.checked)} />Permitir modelos de pago</label>
          <Btn busy={act.busy} onClick={async () => {
            const r = await act.run(() => api<{ selected: Selected; tested: boolean; fallbacks: Fallback[] }>('/auto/select', { body: { mode, allow_paid: paid } }))
            if (r) setResult(r)
            await Promise.all([refresh('/models'), refresh('/auto/selected'), refresh('/stats')])
          }}>Seleccionar y probar automáticamente</Btn>
        </div>
        <div className="mt-3"><Notice error={act.error} /></div>
      </Card>

      {result && (
        <Card title="Modelo seleccionado y verificado con una petición real">
          <p className="text-sm"><span className="font-mono">{result.selected.provider}/{result.selected.model}</span></p>
          {result.fallbacks.length > 0 && (
            <p className="mt-2 text-xs text-muted-foreground">Respaldos ordenados si falla: {result.fallbacks.map((f) => `${f.provider}/${f.model}`).join(', ')}</p>
          )}
        </Card>
      )}

      {saved?.selected ? (
        <Card title="Última selección automática guardada en el dispositivo">
          <p className="text-sm font-mono">{saved.selected.provider}/{saved.selected.model}</p>
        </Card>
      ) : (
        !result && <Empty>Aún no hay ninguna selección automática guardada. Pulsa «Seleccionar y probar automáticamente».</Empty>
      )}
    </Page>
  )
}
