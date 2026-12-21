#!/usr/bin/env python3
"""Permite HTTP en claro SOLO hacia 127.0.0.1/localhost (núcleo Rust embebido) en el proyecto Android
generado por `tauri android init`. Es idempotente y falla con un mensaje claro si la plantilla cambia."""
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "src-tauri/gen/android/app/src/main")
manifest = root / "AndroidManifest.xml"
if not manifest.is_file():
    sys.exit(f"::error::No existe {manifest}: ¿falló `tauri android init`?")

xml_dir = root / "res" / "xml"
xml_dir.mkdir(parents=True, exist_ok=True)
(xml_dir / "network_security_config.xml").write_text(
    """<?xml version="1.0" encoding="utf-8"?>
<network-security-config>
  <domain-config cleartextTrafficPermitted="true">
    <domain includeSubdomains="false">127.0.0.1</domain>
    <domain includeSubdomains="false">localhost</domain>
  </domain-config>
</network-security-config>
""",
    encoding="utf-8",
)

text = manifest.read_text(encoding="utf-8")
if "networkSecurityConfig" not in text:
    text, n = re.subn(
        r"<application\b",
        '<application android:networkSecurityConfig="@xml/network_security_config"',
        text,
        count=1,
    )
    if n != 1:
        sys.exit("::error::No se encontró <application> en AndroidManifest.xml (la plantilla de Tauri cambió).")
# El atributo global habilitaría HTTP en claro hacia cualquier host: se elimina.
text = re.sub(r'\s*android:usesCleartextTraffic="[^"]*"', "", text)
# Sin copias de seguridad automáticas: `master.key` está protegida por una clave del Android Keystore
# que NO se restaura en otro dispositivo; una copia restaurada dejaría los secretos irrecuperables
# (y las claves API cifradas no deben salir del teléfono hacia la nube).
text = re.sub(r'\s*android:allowBackup="[^"]*"', "", text)
text, n = re.subn(r"<application\b", '<application android:allowBackup="false"', text, count=1)
if n != 1:
    sys.exit("::error::No se pudo fijar android:allowBackup en <application>.")
# Voz: permiso de micrófono (se solicita en tiempo de ejecución al usar el dictado) y visibilidad del
# servicio de reconocimiento de voz del sistema (Android 11+ exige declararlo en <queries>).
if "android.permission.RECORD_AUDIO" not in text:
    text, n = re.subn(
        r"(<application\b)",
        '<uses-permission android:name="android.permission.RECORD_AUDIO" />\n    \\1',
        text,
        count=1,
    )
    if n != 1:
        sys.exit("::error::No se pudo añadir el permiso RECORD_AUDIO.")
if "android.speech.RecognitionService" not in text:
    text, n = re.subn(
        r"(<application\b)",
        '<queries>\n        <intent><action android:name="android.speech.RecognitionService" /></intent>\n    </queries>\n    \\1',
        text,
        count=1,
    )
    if n != 1:
        sys.exit("::error::No se pudo añadir <queries> para el reconocimiento de voz.")
# Síntesis de voz: Android 11+ también exige declarar el servicio TTS en <queries>.
if "android.intent.action.TTS_SERVICE" not in text:
    tts_intent = (
        '<intent><action android:name="android.intent.action.TTS_SERVICE" /></intent>'
    )
    if "<queries>" in text:
        text, n = re.subn(
            r"(<queries>)",
            "\\1\n        " + tts_intent,
            text,
            count=1,
        )
    else:
        text, n = re.subn(
            r"(<application\b)",
            f"<queries>\n        {tts_intent}\n    </queries>\n    \\1",
            text,
            count=1,
        )
    if n != 1:
        sys.exit("::error::No se pudo añadir TTS_SERVICE a <queries>.")
manifest.write_text(text, encoding="utf-8")

final = manifest.read_text(encoding="utf-8")
assert "networkSecurityConfig" in final and "usesCleartextTraffic" not in final
assert 'android:allowBackup="false"' in final
assert "android.permission.INTERNET" in final, "falta el permiso INTERNET"
assert "android.permission.RECORD_AUDIO" in final, "falta el permiso RECORD_AUDIO"
assert "android.speech.RecognitionService" in final, "falta el query de reconocimiento"
assert "android.intent.action.TTS_SERVICE" in final, "falta el query de síntesis de voz"
print("Manifiesto parcheado correctamente:")
print(re.search(r"<application[^>]*>", final, re.S).group(0))
