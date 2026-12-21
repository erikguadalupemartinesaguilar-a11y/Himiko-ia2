const exportMode = process.env.HIMIKO_EXPORT === '1'
const coreUrl = process.env.HIMIKO_CORE_URL ?? 'http://127.0.0.1:8787'

/** @type {import('next').NextConfig} */
const nextConfig = {
  images: { unoptimized: true },
  typescript: { ignoreBuildErrors: false },
  // Tauri empaqueta el frontend estático (HIMIKO_EXPORT=1); allí la UI habla con el núcleo Rust embebido.
  // En desarrollo y web, /api se reenvía al servidor Rust local.
  ...(exportMode
    ? { output: 'export' }
    : { async rewrites() { return [{ source: '/api/:path*', destination: `${coreUrl}/api/:path*` }] } }),
}

export default nextConfig
