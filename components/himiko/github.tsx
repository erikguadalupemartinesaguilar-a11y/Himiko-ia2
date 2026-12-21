'use client'

import { useEffect, useRef, useState } from 'react'
import { api, errMsg, refresh, useApi } from '@/lib/api'
import { Btn, Card, Empty, inputCls, Notice, Page, useAction, useProject } from './kit'

type Repo = { full_name: string; private: boolean; default_branch: string; description: string | null }
type Run = { id: number; name: string; status: string; conclusion: string | null; branch: string; url: string; created_at: string }
type Art = { id: number; name: string; size: number; expired: boolean }

export function GitHub() {
  const { data: st } = useApi<{ connected: boolean; client_id_set: boolean }>('/github/status')
  const { id: project } = useProject()
  const act = useAction()
  const [clientId, setClientId] = useState('')
  const [device, setDevice] = useState<{ device_code: string; user_code: string; verification_uri: string; interval: number } | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  const [repo, setRepo] = useState('')
  const [branch, setBranch] = useState('main')
  const [run, setRun] = useState<number | null>(null)
  const { data: repos = [] } = useApi<Repo[]>(st?.connected ? '/github/repos' : null)
  const { data: runs = [] } = useApi<Run[]>(st?.connected && repo ? `/github/runs?repo=${repo}` : null)
  const { data: arts = [] } = useApi<Art[]>(st?.connected && repo && run ? `/github/runs?repo=${repo}&run_id=${run}` : null)
  const [pr, setPr] = useState({ title: '', head: '', base: 'main', body: '' })
  const [newRepo, setNewRepo] = useState({ name: '', private: true })

  useEffect(() => () => clearTimeout(timer.current), [])

  function poll(d: NonNullable<typeof device>, wait: number) {
    timer.current = setTimeout(async () => {
      try {
        const r = await api<{ state: string; message?: string }>('/github/device/poll', { body: { device_code: d.device_code } })
        if (r.state === 'connected') { setDevice(null); refresh('/github/status'); return }
        if (r.state === 'failed') { act.setError(r.message ?? 'Autorización rechazada'); setDevice(null); return }
        poll(d, r.state === 'slow_down' ? wait + 5000 : wait)
      } catch (e) { act.setError(errMsg(e)); setDevice(null) }
    }, wait)
  }

  return (
    <Page title="GitHub" subtitle="Inicio de sesión por Device Flow: el token se guarda cifrado en el núcleo Rust y nunca llega a la interfaz.">
      <Notice error={act.error} ok={act.ok} />
      {!st?.connected ? (
        <Card title="Conectar">
          {!st?.client_id_set && (
            <form className="mb-4 flex flex-col gap-2" onSubmit={async (e) => { e.preventDefault(); await act.run(() => api('/github/client-id', { body: { client_id: clientId } })); refresh('/github/status') }}>
              <p className="text-sm text-muted-foreground">Crea una OAuth App en GitHub (Settings → Developer settings), activa «Device Flow» y pega su Client ID. El Client ID no es secreto.</p>
              <div className="flex gap-2"><input required aria-label="Client ID" placeholder="Client ID" value={clientId} onChange={(e) => setClientId(e.target.value)} className={inputCls} /><Btn type="submit">Guardar</Btn></div>
            </form>
          )}
          {st?.client_id_set && !device && <Btn busy={act.busy} onClick={async () => { const d = await act.run(() => api('/github/device/start', { method: 'POST', body: {} })); if (d) { setDevice(d); poll(d, Math.max(d.interval, 5) * 1000) } }}>Iniciar sesión con GitHub</Btn>}
          {device && (
            <div className="text-sm">
              <p>1. Abre <a className="text-accent underline" href={device.verification_uri} target="_blank" rel="noreferrer">{device.verification_uri}</a></p>
              <p className="mt-1">2. Introduce el código: <code className="rounded bg-secondary px-2 py-1 text-base font-semibold">{device.user_code}</code></p>
              <p className="mt-2 text-muted-foreground">Esperando autorización…</p>
              <Btn variant="ghost" className="mt-2" onClick={() => { clearTimeout(timer.current); setDevice(null) }}>Cancelar</Btn>
            </div>
          )}
        </Card>
      ) : (
        <>
          <Card title="Repositorios">
            <div className="mb-3 flex flex-wrap gap-2">
              <select aria-label="Repositorio" value={repo} onChange={(e) => { setRepo(e.target.value); setRun(null); const r = repos.find((x) => x.full_name === e.target.value); if (r) { setBranch(r.default_branch); setPr((p) => ({ ...p, base: r.default_branch })) } }} className={`${inputCls} max-w-xs`}>
                <option value="">Elegir repositorio…</option>
                {repos.map((r) => <option key={r.full_name} value={r.full_name}>{r.full_name}{r.private ? ' (privado)' : ''}</option>)}
              </select>
              <Btn variant="ghost" busy={act.busy} disabled={!repo} onClick={async () => { const p = await act.run(() => api('/github/clone', { body: { repo } }), 'Repositorio clonado como proyecto'); if (p) refresh('/projects') }}>Clonar como proyecto</Btn>
              <Btn variant="danger" onClick={async () => { if (confirm('¿Cerrar sesión de GitHub en este dispositivo?')) { await api('/github/token', { method: 'DELETE' }); refresh('/github/status') } }}>Cerrar sesión</Btn>
            </div>
            <form className="flex flex-wrap items-center gap-2" onSubmit={async (e) => { e.preventDefault(); const r = await act.run(() => api('/github/repos', { body: newRepo }), 'Repositorio creado'); if (r) { setNewRepo({ name: '', private: true }); refresh('/github/repos') } }}>
              <input required aria-label="Nombre del nuevo repositorio" placeholder="nuevo-repositorio" value={newRepo.name} onChange={(e) => setNewRepo({ ...newRepo, name: e.target.value })} className={`${inputCls} max-w-xs`} />
              <label className="flex items-center gap-1 text-xs"><input type="checkbox" checked={newRepo.private} onChange={(e) => setNewRepo({ ...newRepo, private: e.target.checked })} />Privado</label>
              <Btn type="submit" variant="ghost">Crear repositorio</Btn>
            </form>
          </Card>

          {repo && (
            <>
              <Card title="Sincronizar el proyecto activo">
                {!project ? <p className="text-sm text-muted-foreground">Abre un proyecto en Projects para hacer push/pull.</p> : (
                  <div className="flex flex-wrap items-center gap-2">
                    <input aria-label="Rama" value={branch} onChange={(e) => setBranch(e.target.value)} className={`${inputCls} max-w-40`} />
                    <Btn busy={act.busy} onClick={async () => { if (!confirm(`¿Subir HEAD a ${repo}:${branch}?`)) return; const r = await act.run(() => api(`/projects/${project}/git/remote/push`, { body: { repo, branch } })); if (r) act.setError(null) }}>Push</Btn>
                    <Btn variant="ghost" busy={act.busy} onClick={async () => { await act.run(() => api(`/projects/${project}/git/remote/pull`, { body: { repo, branch } }), 'Pull completado (fast-forward)') }}>Pull</Btn>
                    <span className="text-xs text-muted-foreground">Requiere haber hecho commit en Projects.</span>
                  </div>
                )}
              </Card>
              <Card title="Pull Request">
                <form className="grid gap-2 md:grid-cols-3" onSubmit={async (e) => { e.preventDefault(); const r = await act.run(() => api('/github/pr', { body: { repo, ...pr } })); if (r) act.setError(null) ; if (r) window.open(r.url, '_blank') }}>
                  <input required placeholder="Título" aria-label="Título" value={pr.title} onChange={(e) => setPr({ ...pr, title: e.target.value })} className={inputCls} />
                  <input required placeholder="Rama origen (head)" aria-label="Head" value={pr.head} onChange={(e) => setPr({ ...pr, head: e.target.value })} className={inputCls} />
                  <input required placeholder="Rama destino (base)" aria-label="Base" value={pr.base} onChange={(e) => setPr({ ...pr, base: e.target.value })} className={inputCls} />
                  <textarea placeholder="Descripción" aria-label="Descripción" value={pr.body} onChange={(e) => setPr({ ...pr, body: e.target.value })} className={`${inputCls} md:col-span-3`} />
                  <Btn type="submit" busy={act.busy} className="md:col-span-3 md:justify-self-start">Crear Pull Request</Btn>
                </form>
              </Card>
              <Card title="GitHub Actions">
                {runs.length === 0 ? <Empty>Sin ejecuciones.</Empty> : (
                  <ul className="divide-y divide-border text-sm">
                    {runs.map((r) => (
                      <li key={r.id} className="flex flex-wrap items-center gap-3 py-2">
                        <span className="flex-1">{r.name} <span className="text-xs text-muted-foreground">· {r.branch}</span></span>
                        <span className={`text-xs ${r.conclusion === 'success' ? 'text-accent' : r.conclusion ? 'text-destructive' : 'text-muted-foreground'}`}>{r.conclusion ?? r.status}</span>
                        <Btn variant="ghost" className="px-2 py-1 text-xs" onClick={() => setRun(r.id)}>Artifacts</Btn>
                        <a className="text-xs text-accent underline" href={r.url} target="_blank" rel="noreferrer">Abrir</a>
                      </li>
                    ))}
                  </ul>
                )}
                {run && (arts.length === 0 ? <p className="mt-3 text-sm text-muted-foreground">Esta ejecución no tiene artifacts.</p> : (
                  <ul className="mt-3 text-sm">
                    {arts.map((a) => <li key={a.id}>{a.name} · {(a.size / 1e6).toFixed(1)} MB{a.expired && ' (expirado)'} — descárgalo desde GitHub → Actions → la ejecución → Artifacts.</li>)}
                  </ul>
                ))}
              </Card>
            </>
          )}
        </>
      )}
    </Page>
  )
}
