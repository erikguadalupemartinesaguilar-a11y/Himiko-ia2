'use client'

import Image from 'next/image'
import { Cable, Cpu, MessageSquare, Pencil, Plus, Search, Settings, Trash2, Wrench } from 'lucide-react'

export type Conv = { id: string; title: string }

export function Sidebar({ convs, activeId, search, onSearch, onNew, onOpen, onRename, onDelete, onNavigate }: {
  convs: Conv[]; activeId: string | null; search: string; onSearch: (s: string) => void
  onNew: () => void; onOpen: (id: string) => void; onRename: (c: Conv) => void; onDelete: (c: Conv) => void
  onNavigate: (view: string) => void
}) {
  return (
    <div className="flex h-full min-h-0 flex-col gap-3 p-3">
      <div className="flex items-center gap-2 px-1 pt-1">
        <Image src="/icon.png" alt="" width={28} height={28} className="size-7 rounded-lg" />
        <span className="text-sm font-semibold tracking-wide">HIMIKO IA</span>
      </div>
      <button onClick={onNew} className="flex items-center gap-2 rounded-xl bg-primary px-4 py-3 text-sm font-medium text-primary-foreground transition-opacity hover:opacity-90">
        <Plus className="size-4" aria-hidden />Nueva conversación
      </button>
      <label className="relative block">
        <Search className="absolute left-3 top-2.5 size-4 text-muted-foreground" aria-hidden />
        <input value={search} onChange={(e) => onSearch(e.target.value)} placeholder="Buscar en el historial…" aria-label="Buscar en el historial"
          className="w-full rounded-lg border border-input bg-background py-2 pl-9 pr-3 text-sm focus-visible:outline-2 focus-visible:outline-ring" />
      </label>
      <nav aria-label="Conversaciones" className="min-h-0 flex-1 overflow-y-auto">
        {convs.length === 0 ? (
          <p className="px-2 py-6 text-center text-sm text-muted-foreground">{search ? 'No hay conversaciones con ese texto.' : 'Aún no tienes conversaciones. Escribe un mensaje para empezar.'}</p>
        ) : (
          <ul className="flex flex-col gap-0.5">
            {convs.map((c) => (
              <li key={c.id} className={`group flex items-center rounded-lg ${activeId === c.id ? 'bg-secondary' : 'hover:bg-secondary/60'}`}>
                <button onClick={() => onOpen(c.id)} className="flex min-w-0 flex-1 items-center gap-2 px-2.5 py-2.5 text-left text-sm">
                  <MessageSquare className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                  <span className="truncate">{c.title}</span>
                </button>
                <button aria-label={`Renombrar ${c.title}`} onClick={() => onRename(c)} className="rounded-md p-2 text-muted-foreground hover:text-foreground"><Pencil className="size-3.5" /></button>
                <button aria-label={`Eliminar ${c.title}`} onClick={() => onDelete(c)} className="rounded-md p-2 text-muted-foreground hover:text-destructive"><Trash2 className="size-3.5" /></button>
              </li>
            ))}
          </ul>
        )}
      </nav>
      <div className="flex flex-col gap-0.5 border-t border-border pt-2">
        {([['ai-center', Cpu, 'Centro de IA'], ['models', Cable, 'Conexiones y modelos'], ['tools', Wrench, 'Herramientas'], ['settings', Settings, 'Ajustes']] as const).map(([id, Icon, label]) => (
          <button key={id} onClick={() => onNavigate(id)} className="flex items-center gap-3 rounded-lg px-2.5 py-2.5 text-sm text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground">
            <Icon className="size-4" aria-hidden />{label}
          </button>
        ))}
      </div>
    </div>
  )
}
