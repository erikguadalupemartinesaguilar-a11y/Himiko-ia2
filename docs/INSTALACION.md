# Instalar y configurar HIMIKO IA

## Desarrollo en el navegador
`pnpm install && pnpm dev` arranca el núcleo Rust (127.0.0.1:8787, datos en `./data`) y la interfaz (puerto 3000).
Requiere Rust estable. Los datos (SQLite, claves cifradas) quedan en `./data` (ignorado por Git).

## Obtener el APK de depuración con GitHub Actions
Guía paso a paso en `docs/GITHUB_ACTIONS.md`. Resumen: sube el repositorio a GitHub (rama `main`), abre
**Actions → Android APK → Run workflow** y descarga el artifact `himiko-ai-hub-debug-apk`.
El APK de producción firmado es opcional: ver `docs/APK_PRODUCCION.md`.

## Primer uso
1. **API Manager**: añade una clave y pulsa *Validar*.
2. **Model Scanner**: *Escanear modelos*, opcionalmente *Probar* para medir disponibilidad y latencia.
3. **AI Chat**: elige modelo o AUTO AI.
4. **GitHub**: crea una OAuth App con *Device Flow*, pega su Client ID e inicia sesión.
