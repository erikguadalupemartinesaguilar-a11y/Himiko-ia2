'use client'

import { useState } from 'react'
import { api, useApi } from '@/lib/api'
import { Btn, Card, NeedProject, Notice, Page, useAction, useProject } from './kit'

export function ApkBuilder() {
  const { id } = useProject()
  const { data: det } = useApi<{ android: boolean; gradle_wrapper?: boolean; modules?: string[] }>(id ? `/projects/${id}/apk` : null)
  const [release, setRelease] = useState(false)
  const [tests, setTests] = useState(true)
  const [rust, setRust] = useState(false)
  const [yaml, setYaml] = useState<{ path: string; yaml: string } | null>(null)
  const act = useAction()
  if (!id) return <Page title="APK Builder"><NeedProject /></Page>
  return (
    <Page title="APK Builder" subtitle="Compila en GitHub Actions: no hace falta Android SDK en este equipo. Genera el workflow, súbelo a GitHub y descarga el APK desde Artifacts.">
      <Card title="Proyecto">
        {det?.android ? <p className="text-sm">Proyecto Android detectado · módulos: {det.modules?.join(', ') || '—'} · {det.gradle_wrapper ? 'con' : 'SIN'} Gradle Wrapper</p> : <p className="text-sm text-muted-foreground">No se detectó un proyecto Gradle Android en este proyecto. Puedes generar el workflow igualmente.</p>}
      </Card>
      <Card title="Opciones del workflow">
        <div className="flex flex-col gap-2 text-sm">
          <label className="flex items-center gap-2"><input type="radio" checked={!release} onChange={() => setRelease(false)} />APK Debug (firma de depuración)</label>
          <label className="flex items-center gap-2"><input type="radio" checked={release} onChange={() => setRelease(true)} />APK Release (firma con Secrets: KEYSTORE_BASE64, KEYSTORE_PASSWORD, KEY_ALIAS, KEY_PASSWORD)</label>
          <label className="flex items-center gap-2"><input type="checkbox" checked={tests} onChange={(e) => setTests(e.target.checked)} />Ejecutar pruebas antes</label>
          <label className="flex items-center gap-2"><input type="checkbox" checked={rust} onChange={(e) => setRust(e.target.checked)} />Compilar librerías Rust para Android (cargo-ndk)</label>
        </div>
        <Btn className="mt-4" busy={act.busy} onClick={async () => { const r = await act.run(() => api(`/projects/${id}/apk/workflow`, { body: { release, run_tests: tests, rust_android: rust } }), 'Workflow escrito en el proyecto'); if (r) setYaml(r) }}>Generar workflow</Btn>
        <div className="mt-3"><Notice error={act.error} ok={act.ok} /></div>
      </Card>
      {yaml && <Card title={yaml.path}><pre className="max-h-96 overflow-auto text-xs">{yaml.yaml}</pre><p className="mt-3 text-xs text-muted-foreground">Siguiente paso: GitHub → sube el proyecto (push) → pestaña Actions del repositorio → descarga el artifact.</p></Card>}
    </Page>
  )
}
