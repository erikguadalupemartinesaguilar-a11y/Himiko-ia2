# APK de producción (firmado)

1. Crear la clave de firma (una sola vez; guárdala y haz copia, no se puede recuperar):
   ```bash
   keytool -genkeypair -v -keystore release.jks -alias himiko -keyalg RSA -keysize 4096 -validity 10000
   base64 -w0 release.jks   # copia la salida
   ```
2. En GitHub: Settings -> Secrets and variables -> Actions, crear `KEYSTORE_BASE64` (salida anterior),
   `KEYSTORE_PASSWORD`, `KEY_ALIAS` (`himiko`) y `KEY_PASSWORD`.
3. Actions -> **Android APK** -> Run workflow con `release = true`.
4. Descargar el artifact `himiko-ai-hub-release-apk`. El workflow alinea (`zipalign`), firma (`apksigner`) y verifica el APK.
5. Antes de publicar: instalar el APK Debug en un dispositivo real y revisar `docs/LIMITACIONES.md`
   (apartado «Escrito pero NO probado»).

Para Google Play se necesita un AAB (`pnpm tauri android build --aab`) en lugar de APK.
