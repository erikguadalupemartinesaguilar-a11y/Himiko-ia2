import type { Metadata, Viewport } from 'next'
import './globals.css'

export const metadata: Metadata = {
  title: 'HIMIKO IA',
  description: 'Asistente de inteligencia artificial: chat, voz y herramientas',
  applicationName: 'HIMIKO IA',
  icons: {
    icon: [{ url: '/icon.png', sizes: '512x512', type: 'image/png' }, { url: '/icon-32x32.png', sizes: '32x32', type: 'image/png' }],
    apple: [{ url: '/apple-icon.png', sizes: '180x180', type: 'image/png' }],
  },
}

export const viewport: Viewport = {
  colorScheme: 'light dark',
  themeColor: [
    { media: '(prefers-color-scheme: light)', color: '#faf9fc' },
    { media: '(prefers-color-scheme: dark)', color: '#15121f' },
  ],
  width: 'device-width',
  initialScale: 1,
  viewportFit: 'cover',
}

// Aplica el tema guardado antes de pintar para evitar el parpadeo claro/oscuro.
const THEME_SCRIPT = `try{var t=localStorage.getItem('himiko-theme')||'system';var d=t==='dark'||(t==='system'&&matchMedia('(prefers-color-scheme: dark)').matches);document.documentElement.classList.toggle('dark',d)}catch(e){}`

export default function RootLayout({ children }: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="es" suppressHydrationWarning>
      <head>
        <script dangerouslySetInnerHTML={{ __html: THEME_SCRIPT }} />
      </head>
      <body className="antialiased font-sans">{children}</body>
    </html>
  )
}
