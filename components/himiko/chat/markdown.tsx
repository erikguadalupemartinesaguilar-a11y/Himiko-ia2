'use client'

import { Fragment, useState, type ReactNode } from 'react'
import { Check, Copy } from 'lucide-react'

/* Renderizador de Markdown propio (sin dependencias): solo crea elementos React, nunca HTML en bruto. */

const KEYWORDS = new Set((
  'as async await break case catch class const continue def default defer del do elif else enum except export extends false finally fn for from func function go if impl import in interface is lambda let loop match mod mut new nil none null of pass priv pub raise return self static struct super switch this throw trait true try type typeof use var void while with yield ' +
  'SELECT FROM WHERE INSERT INTO UPDATE DELETE CREATE TABLE JOIN ON GROUP BY ORDER LIMIT AND OR NOT'
).split(' '))

type Tok = { t: 'c' | 's' | 'n' | 'k' | 'x'; v: string }
const TOKEN = /(\/\/[^\n]*|#[^\n]*|\/\*[\s\S]*?\*\/|--[^\n]*)|("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`(?:\\.|[^`\\])*`)|(\b\d+(?:\.\d+)?\b)|([A-Za-z_]\w*)/g

export function highlight(code: string): Tok[] {
  const out: Tok[] = []
  let last = 0
  for (const m of code.matchAll(TOKEN)) {
    if (m.index > last) out.push({ t: 'x', v: code.slice(last, m.index) })
    if (m[1]) out.push({ t: 'c', v: m[1] })
    else if (m[2]) out.push({ t: 's', v: m[2] })
    else if (m[3]) out.push({ t: 'n', v: m[3] })
    else out.push({ t: KEYWORDS.has(m[4]) ? 'k' : 'x', v: m[4] })
    last = m.index + m[0].length
  }
  if (last < code.length) out.push({ t: 'x', v: code.slice(last) })
  return out
}

const TOK_CLS: Record<Tok['t'], string> = {
  c: 'text-muted-foreground italic', s: 'text-emerald-500', n: 'text-amber-500', k: 'text-violet-400 font-medium', x: '',
}

export function copyText(text: string) {
  if (navigator.clipboard?.writeText) return navigator.clipboard.writeText(text)
  const ta = document.createElement('textarea')
  ta.value = text; document.body.appendChild(ta); ta.select(); document.execCommand('copy'); ta.remove()
  return Promise.resolve()
}

export function CopyButton({ text, label = 'Copiar', className = '' }: { text: string; label?: string; className?: string }) {
  const [done, setDone] = useState(false)
  return (
    <button
      type="button"
      aria-label={label}
      onClick={async () => { await copyText(text); setDone(true); setTimeout(() => setDone(false), 1500) }}
      className={`inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground ${className}`}
    >
      {done ? <Check className="size-3.5" aria-hidden /> : <Copy className="size-3.5" aria-hidden />}
      {done ? 'Copiado' : label}
    </button>
  )
}

function CodeBlock({ lang, code }: { lang: string; code: string }) {
  return (
    <div className="my-3 overflow-hidden rounded-xl border border-border bg-muted/60">
      <div className="flex items-center justify-between border-b border-border px-3 py-1">
        <span className="text-xs text-muted-foreground">{lang || 'código'}</span>
        <CopyButton text={code} label="Copiar código" />
      </div>
      <pre className="overflow-x-auto p-3 text-[13px] leading-relaxed"><code>
        {highlight(code).map((k, i) => <span key={i} className={TOK_CLS[k.t]}>{k.v}</span>)}
      </code></pre>
    </div>
  )
}

const safeUrl = (u: string) => (/^https?:\/\//i.test(u) ? u : null)

function inline(src: string): ReactNode[] {
  const out: ReactNode[] = []
  const re = /(`[^`\n]+`)|(\*\*[^*\n]+\*\*)|(\*[^*\n]+\*)|(\[[^\]\n]+\]\([^)\s]+\))/g
  let last = 0, k = 0
  for (const m of src.matchAll(re)) {
    if (m.index > last) out.push(src.slice(last, m.index))
    const s = m[0]
    if (m[1]) out.push(<code key={k++} className="rounded bg-muted px-1 py-0.5 text-[0.9em]">{s.slice(1, -1)}</code>)
    else if (m[2]) out.push(<strong key={k++}>{s.slice(2, -2)}</strong>)
    else if (m[3]) out.push(<em key={k++}>{s.slice(1, -1)}</em>)
    else {
      const [, text, url] = /^\[([^\]]+)\]\(([^)]+)\)$/.exec(s)!
      const href = safeUrl(url)
      out.push(href ? <a key={k++} href={href} target="_blank" rel="noopener noreferrer" className="text-primary underline underline-offset-2">{text}</a> : text)
    }
    last = m.index + s.length
  }
  if (last < src.length) out.push(src.slice(last))
  return out
}

export function Markdown({ text }: { text: string }) {
  const blocks: ReactNode[] = []
  const parts = text.split(/```/)
  parts.forEach((part, pi) => {
    if (pi % 2 === 1) {
      const nl = part.indexOf('\n')
      const lang = nl >= 0 ? part.slice(0, nl).trim() : ''
      const code = (nl >= 0 ? part.slice(nl + 1) : part).replace(/\n$/, '')
      blocks.push(<CodeBlock key={`c${pi}`} lang={lang} code={code} />)
      return
    }
    const lines = part.split('\n')
    let i = 0
    while (i < lines.length) {
      const line = lines[i]
      if (!line.trim()) { i++; continue }
      const h = /^(#{1,4})\s+(.*)$/.exec(line)
      if (h) {
        const cls = ['text-xl', 'text-lg', 'text-base', 'text-base'][h[1].length - 1]
        blocks.push(<p key={`${pi}-${i}`} className={`mt-4 mb-1 font-semibold ${cls}`}>{inline(h[2])}</p>)
        i++; continue
      }
      if (/^\s*([-*+]|\d+\.)\s+/.test(line)) {
        const ordered = /^\s*\d+\./.test(line)
        const items: string[] = []
        while (i < lines.length && /^\s*([-*+]|\d+\.)\s+/.test(lines[i])) { items.push(lines[i].replace(/^\s*([-*+]|\d+\.)\s+/, '')); i++ }
        const L = ordered ? 'ol' : 'ul'
        blocks.push(<L key={`${pi}-${i}`} className={`my-2 ml-5 flex flex-col gap-1 ${ordered ? 'list-decimal' : 'list-disc'}`}>{items.map((t, j) => <li key={j}>{inline(t)}</li>)}</L>)
        continue
      }
      if (/^>\s?/.test(line)) {
        const q: string[] = []
        while (i < lines.length && /^>\s?/.test(lines[i])) { q.push(lines[i].replace(/^>\s?/, '')); i++ }
        blocks.push(<blockquote key={`${pi}-${i}`} className="my-2 border-l-2 border-primary/50 pl-3 text-muted-foreground">{inline(q.join(' '))}</blockquote>)
        continue
      }
      if (/^\|.*\|\s*$/.test(line) && /^\|?[\s:|-]+\|?\s*$/.test(lines[i + 1] ?? '')) {
        const row = (l: string) => l.replace(/^\||\|\s*$/g, '').split('|').map((c) => c.trim())
        const head = row(line); i += 2
        const body: string[][] = []
        while (i < lines.length && /^\|.*\|\s*$/.test(lines[i])) { body.push(row(lines[i])); i++ }
        blocks.push(
          <div key={`${pi}-${i}`} className="my-3 overflow-x-auto rounded-lg border border-border">
            <table className="w-full text-sm">
              <thead className="bg-muted/60"><tr>{head.map((c, j) => <th key={j} className="px-3 py-1.5 text-left font-medium">{inline(c)}</th>)}</tr></thead>
              <tbody>{body.map((r, j) => <tr key={j} className="border-t border-border">{r.map((c, k) => <td key={k} className="px-3 py-1.5">{inline(c)}</td>)}</tr>)}</tbody>
            </table>
          </div>,
        )
        continue
      }
      if (/^---+\s*$/.test(line)) { blocks.push(<hr key={`${pi}-${i}`} className="my-3 border-border" />); i++; continue }
      const para: string[] = []
      while (i < lines.length && lines[i].trim() && !/^(#{1,4}\s|\s*([-*+]|\d+\.)\s|>\s?|---+\s*$)/.test(lines[i])) { para.push(lines[i]); i++ }
      blocks.push(<p key={`${pi}-${i}`} className="my-2 whitespace-pre-wrap">{para.map((l, j) => <Fragment key={j}>{j > 0 && '\n'}{inline(l)}</Fragment>)}</p>)
    }
  })
  return <div className="text-pretty text-[15px] leading-relaxed">{blocks}</div>
}
