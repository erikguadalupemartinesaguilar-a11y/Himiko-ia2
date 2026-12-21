// Compila la interfaz como sitio estático para Tauri. Sustituye a `VAR=valor comando`, que no
// funciona en Windows (cmd/PowerShell); este script es idéntico en Windows, Linux y macOS.
import { spawnSync } from 'node:child_process'

const env = {
  ...process.env,
  HIMIKO_EXPORT: '1',
  NEXT_PUBLIC_CORE_URL: process.env.NEXT_PUBLIC_CORE_URL ?? 'http://127.0.0.1:8787',
}
const r = spawnSync('pnpm', ['exec', 'next', 'build'], {
  stdio: 'inherit',
  env,
  shell: process.platform === 'win32', // en Windows pnpm es pnpm.cmd
})
if (r.error) {
  console.error(`No se pudo ejecutar pnpm: ${r.error.message}`)
  process.exit(1)
}
process.exit(r.status ?? 1)
