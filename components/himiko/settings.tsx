'use client'

import { useEffect, useState } from 'react'
import { Moon, ShieldCheck, Smartphone, Sun } from 'lucide-react'
import { useApi } from '@/lib/api'
import { useAllowPaid, useTheme, useVoicePrefs, type Theme } from '@/lib/prefs'
import { canListen, canSpeak, spanishVoices, speak } from '@/lib/voice'
import { Card } from './kit'
import { Bar } from './tools'

const THEMES: [Theme, string, typeof Sun][] = [['system', 'Automático', Smartphone], ['light', 'Claro', Sun], ['dark', 'Oscuro', Moon]]

export function SettingsScreen({ onBack }: { onBack: () => void }) {
  const { data: health, error } = useApi<{ ok: boolean; version: string }>('/health')
  const [theme, setTheme] = useTheme()
  const [voice, setVoice] = useVoicePrefs()
  const [paid, setPaid] = useAllowPaid()
  const [voices, setVoices] = useState<SpeechSynthesisVoice[]>([])
  const [testErr, setTestErr] = useState<string | null>(null)

  useEffect(() => {
    if (!canSpeak() || typeof window === 'undefined' || !('speechSynthesis' in window)) return
    const load = () => setVoices(spanishVoices())
    load()
    window.speechSynthesis.addEventListener('voiceschanged', load)
    return () => window.speechSynthesis.removeEventListener('voiceschanged', load)
  }, [])

  return (
    <div className="flex h-full flex-col">
      <Bar title="Ajustes" onBack={onBack} />
      <div className="min-h-0 flex-1 overflow-y-auto p-4 md:p-8">
        <div className="mx-auto flex max-w-2xl flex-col gap-4">
          <Card title="Apariencia">
            <div role="radiogroup" aria-label="Tema" className="grid grid-cols-3 gap-2">
              {THEMES.map(([id, label, Icon]) => (
                <button key={id} role="radio" aria-checked={theme === id} onClick={() => setTheme(id)}
                  className={`flex flex-col items-center gap-1.5 rounded-xl border px-3 py-3 text-sm transition-colors ${theme === id ? 'border-primary bg-primary/10' : 'border-border hover:bg-secondary'}`}>
                  <Icon className="size-5" aria-hidden />{label}
                </button>
              ))}
            </div>
          </Card>

          <Card title="Voz">
            <p className="mb-3 text-xs text-muted-foreground">
              Dictado: {canListen() ? 'disponible' : 'no disponible en este dispositivo (usa el micrófono del teclado de Android)'} · Lectura en voz alta: {canSpeak() ? 'disponible' : 'no disponible'}
            </p>
            {canSpeak() && (
              <div className="flex flex-col gap-4 text-sm">
                <label className="flex items-center justify-between gap-3">Leer cada respuesta automáticamente
                  <input type="checkbox" className="size-5" checked={voice.autoRead} onChange={(e) => setVoice({ autoRead: e.target.checked })} />
                </label>
                <label className="flex flex-col gap-1">Velocidad ({voice.rate.toFixed(1)}×)
                  <input type="range" min={0.5} max={2} step={0.1} value={voice.rate} onChange={(e) => setVoice({ rate: Number(e.target.value) })} />
                </label>
                <label className="flex flex-col gap-1">Volumen ({Math.round(voice.volume * 100)} %)
                  <input type="range" min={0} max={1} step={0.1} value={voice.volume} onChange={(e) => setVoice({ volume: Number(e.target.value) })} />
                </label>
                {voices.length > 0 && (
                  <label className="flex flex-col gap-1">Voz
                    <select value={voice.voiceURI} onChange={(e) => setVoice({ voiceURI: e.target.value })} className="rounded-lg border border-input bg-background px-3 py-2">
                      <option value="">Predeterminada en español</option>
                      {voices.map((v) => <option key={v.voiceURI} value={v.voiceURI}>{v.name} ({v.lang})</option>)}
                    </select>
                  </label>
                )}
                <button className="self-start rounded-lg bg-secondary px-4 py-2 font-medium hover:bg-secondary/70"
                  onClick={() => { setTestErr(null); speak('Hola, soy HIMIKO. Así suena mi voz.', voice, () => {}, setTestErr) }}>Probar voz</button>
                {testErr && <p role="alert" className="text-destructive">{testErr}</p>}
              </div>
            )}
          </Card>

          <Card title="Modelos">
            <label className="flex items-center justify-between gap-3 text-sm">
              <span>Permitir que el modo Automático use modelos de pago<span className="block text-xs text-muted-foreground">Desactivado: solo se usarán modelos gratuitos.</span></span>
              <input type="checkbox" className="size-5 shrink-0" checked={paid} onChange={(e) => setPaid(e.target.checked)} />
            </label>
          </Card>

          <Card title="Privacidad y seguridad">
            <ul className="flex flex-col gap-2 text-sm">
              {[
                'Tus conversaciones se guardan solo en este dispositivo.',
                'Las claves API se cifran (AES-256-GCM) y la interfaz solo recibe versiones enmascaradas.',
                'El texto que escribas o dictes se envía únicamente al proveedor de IA que elijas.',
                'La terminal no usa shell: solo ejecutables permitidos, sin encadenar comandos y con tiempo máximo.',
                'Eliminar claves, conversaciones o proyectos pide confirmación.',
              ].map((t) => <li key={t} className="flex gap-2"><ShieldCheck className="mt-0.5 size-4 shrink-0 text-accent" aria-hidden />{t}</li>)}
            </ul>
          </Card>

          <Card title="Estado">
            <p className="text-sm">{error ? 'Sin conexión con el núcleo de HIMIKO.' : health ? `Núcleo conectado · versión ${health.version}` : 'Comprobando…'}</p>
          </Card>
        </div>
      </div>
    </div>
  )
}
