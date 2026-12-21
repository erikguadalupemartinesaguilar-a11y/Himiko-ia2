'use client'

import { ArrowLeft, ChevronRight } from 'lucide-react'
import { CATEGORIES, TOOLS } from './screens'
import { AiTeam } from './ai-team'
import { ApkBuilder } from './apk-builder'
import { AutoAi } from './auto-ai'
import { CodeEditor } from './editor'
import { FileManager } from './files'
import { GitHub } from './github'
import { Projects } from './projects'
import { ModelScanner } from './scanner'
import { Terminal } from './terminal'

const VIEWS: Record<string, () => React.JSX.Element> = {
  scanner: ModelScanner, auto: AutoAi, team: AiTeam, projects: Projects,
  files: FileManager, editor: CodeEditor, github: GitHub, terminal: Terminal, apk: ApkBuilder,
}

export const isToolId = (id: string) => id in VIEWS

/** Pantalla completa de una herramienta concreta. */
export function ToolScreen({ id, onBack }: { id: string; onBack: () => void }) {
  const tool = TOOLS.find((t) => t.id === id)
  const View = VIEWS[id]
  if (!tool || !View) return <Bar title="Herramienta no encontrada" onBack={onBack} />
  return (
    <div className="flex h-full flex-col">
      <Bar title={tool.label} onBack={onBack} />
      <div className="min-h-0 flex-1 overflow-y-auto p-4 md:p-8"><View /></div>
    </div>
  )
}

/** Sección «Herramientas»: categorías con las funciones avanzadas; cada una se abre en la pila de navegación. */
export function Tools({ onBack, onOpen }: { onBack: () => void; onOpen: (id: string) => void }) {
  return (
    <div className="flex h-full flex-col">
      <Bar title="Herramientas" onBack={onBack} />
      <div className="min-h-0 flex-1 overflow-y-auto p-4 md:p-8">
        <div className="mx-auto flex max-w-3xl flex-col gap-8">
          <p className="text-pretty text-sm text-muted-foreground">Funciones avanzadas para quien las necesite. Para conversar con la IA no hace falta usar nada de esto.</p>
          {CATEGORIES.map((cat) => (
            <section key={cat} aria-label={cat}>
              <h2 className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">{cat}</h2>
              <ul className="flex flex-col gap-2">
                {TOOLS.filter((t) => t.category === cat).map((t) => (
                  <li key={t.id}>
                    <button onClick={() => onOpen(t.id)} className="flex w-full items-center gap-3 rounded-2xl border border-border bg-card px-4 py-3.5 text-left transition-colors hover:border-primary">
                      <t.icon className="size-5 shrink-0 text-primary" aria-hidden />
                      <span className="min-w-0 flex-1"><span className="block text-sm font-medium">{t.label}</span><span className="block text-xs text-muted-foreground">{t.description}</span></span>
                      <ChevronRight className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      </div>
    </div>
  )
}

export function Bar({ title, onBack }: { title: string; onBack: () => void }) {
  return (
    <header className="flex items-center gap-2 border-b border-border px-3 pb-2 pt-[max(0.5rem,env(safe-area-inset-top))]">
      <button aria-label="Volver" onClick={onBack} className="rounded-full p-2 hover:bg-secondary"><ArrowLeft className="size-5" /></button>
      <h1 className="text-base font-semibold">{title}</h1>
    </header>
  )
}
