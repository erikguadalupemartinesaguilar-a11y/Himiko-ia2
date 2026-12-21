'use client'

import { useCallback, useEffect, useRef, useState } from 'react'
import { Chat } from './chat'
import { ProjectCtx } from './kit'
import { ConnectionsScreen } from './connections'
import { SettingsScreen } from './settings'
import { AiCenter } from './ai-center'
import { isToolId, ToolScreen, Tools } from './tools'

declare global {
  interface Window {
    __HIMIKO_HANDLE_BACK__?: () => 'handled' | 'exit'
  }
}

/** El chat es la pantalla principal; lo demás se apila encima y el botón Atrás (incluido el nativo Android) va desapilando. */
export function AppShell() {
  const [stack, setStack] = useState<string[]>(['chat'])
  const stackRef = useRef(stack)
  const [project, setProject] = useState<string | null>(null)
  const view = stack[stack.length - 1]

  const commit = useCallback((next: string[]) => {
    stackRef.current = next
    setStack(next)
  }, [])

  const push = useCallback((v: string) => {
    const cur = stackRef.current
    if (cur[cur.length - 1] === v) return
    const next = [...cur, v]
    commit(next)
    if (typeof window !== 'undefined') window.history.pushState({ himiko: true, depth: next.length - 1 }, '')
  }, [commit])

  const back = useCallback(() => {
    if (stackRef.current.length <= 1) return
    // Mantiene sincronizada la pila con el historial: el botón Atrás físico de Android
    // usa el mismo historial y, si no se retrocede en él, reabriría la pantalla cerrada.
    if (typeof window !== 'undefined' && window.history.state?.himiko) {
      window.history.back()
    } else {
      commit(stackRef.current.slice(0, -1))
    }
  }, [commit])

  useEffect(() => {
    if (typeof window === 'undefined') return
    window.history.replaceState({ ...(window.history.state ?? {}), himiko: true, depth: 0 }, '')
    const onPop = (e: PopStateEvent) => {
      const cur = stackRef.current
      if (cur.length <= 1) return
      const depth = e.state && e.state.himiko && typeof e.state.depth === 'number' ? e.state.depth : cur.length - 2
      commit(cur.slice(0, Math.max(1, Math.min(cur.length, depth + 1))))
    }
    // El botón Atrás físico de Android pregunta primero a la app: 'handled' si cerró una pantalla, 'exit' si debe salir.
    window.__HIMIKO_HANDLE_BACK__ = () => {
      if (stackRef.current.length <= 1) return 'exit'
      window.history.back()
      return 'handled'
    }
    window.addEventListener('popstate', onPop)
    return () => {
      window.removeEventListener('popstate', onPop)
      delete window.__HIMIKO_HANDLE_BACK__
    }
  }, [commit])

  return (
    <ProjectCtx.Provider value={{ id: project, set: setProject }}>
      <div className="h-dvh overflow-hidden">
        {/* El chat permanece montado para no perder la conversación ni cortar una respuesta en curso. */}
        <div className={view === 'chat' ? 'h-full' : 'hidden'}><Chat onNavigate={push} /></div>
        {view === 'tools' && <Tools onBack={back} onOpen={(id) => push(`tool:${id}`)} />}
        {view.startsWith('tool:') && (() => {
          const id = view.slice('tool:'.length)
          return isToolId(id) ? <ToolScreen id={id} onBack={back} /> : <Tools onBack={back} onOpen={(t) => push(`tool:${t}`)} />
        })()}
        {view === 'models' && <ConnectionsScreen onBack={back} />}
        {view === 'settings' && <SettingsScreen onBack={back} />}
        {view === 'ai-center' && <AiCenter onBack={back} />}
      </div>
    </ProjectCtx.Provider>
  )
}
