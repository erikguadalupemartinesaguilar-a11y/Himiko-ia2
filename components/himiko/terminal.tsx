'use client'

import { useState } from 'react'
import { api, useApi } from '@/lib/api'
import { Btn, Card, inputCls, NeedProject, Notice, Page, useAction, useProject } from './kit'

type Out = { cmd: string; stdout: string; stderr: string; exit_code: number | null; timed_out: boolean; cancelled?: boolean; truncated?: boolean }

export function Terminal() {
  const { id } = useProject()
  const { data: info } = useApi<{ allowed: string[]; tools: { name: string; available: boolean }[] }>('/terminal/info')
  const [cmd, setCmd] = useState('')
  const [log, setLog] = useState<Out[]>([])
  const act = useAction()
  if (!id) return <Page title="Terminal"><NeedProject /></Page>
  return (
    <Page title="Terminal" subtitle="Sin shell: echo, pwd, ls y cat van integrados; el resto son ejecutables permitidos, en la carpeta del proyecto, con límite de 120 s. Se rechazan ; | & > < ` $ y rutas fuera del proyecto.">
      <Card>
        <form className="flex gap-2" onSubmit={async (e) => {
          e.preventDefault()
          const c = cmd
          const r = await act.run(() => api<Omit<Out, 'cmd'>>(`/projects/${id}/terminal`, { body: { command: c } }))
          if (r) { setLog((l) => [...l, { cmd: c, ...r }]); setCmd('') }
        }}>
          <input aria-label="Comando" autoComplete="off" spellCheck={false} placeholder="git status" value={cmd} onChange={(e) => setCmd(e.target.value)} className={`${inputCls} font-mono`} />
          <Btn type="submit" busy={act.busy} disabled={!cmd.trim()}>Ejecutar</Btn>
        </form>
        <div className="mt-2"><Notice error={act.error} /></div>
        {info && <p className="mt-2 text-xs text-muted-foreground">Permitidos: {info.allowed.join(', ')}. Disponibles aquí: {info.tools.filter((t) => t.available).map((t) => t.name).join(', ') || 'ninguno'}</p>}
      </Card>
      <div className="rounded-lg border border-border bg-background p-4 font-mono text-xs">
        {log.length === 0 && <p className="text-muted-foreground">Sin salida todavía.</p>}
        {log.map((o, i) => (
          <div key={i} className="mb-3">
            <p className="text-accent">$ {o.cmd}</p>
            {o.stdout && <pre className="whitespace-pre-wrap">{o.stdout}</pre>}
            {o.stderr && <pre className="whitespace-pre-wrap text-destructive">{o.stderr}</pre>}
            {o.truncated && <p className="text-muted-foreground">(salida recortada: se muestra solo el primer megabyte)</p>}
            <p className="text-muted-foreground">{o.cancelled ? 'cancelado' : o.timed_out ? 'tiempo agotado' : `código de salida ${o.exit_code ?? 'desconocido'}`}</p>
          </div>
        ))}
      </div>
      {log.length > 0 && <Btn variant="ghost" className="self-start" onClick={() => setLog([])}>Limpiar</Btn>}
    </Page>
  )
}
