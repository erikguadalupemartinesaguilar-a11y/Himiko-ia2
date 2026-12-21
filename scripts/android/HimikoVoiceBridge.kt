package __PACKAGE__

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.webkit.JavascriptInterface
import android.webkit.WebView
import org.json.JSONObject
import java.util.Locale

/**
 * Puente de voz nativo para el WebView de HIMIKO:
 * - Reconocimiento de voz con SpeechRecognizer (permiso RECORD_AUDIO en tiempo de ejecución).
 * - Síntesis con TextToSpeech en español (es-ES).
 * Los eventos se envían a JavaScript como CustomEvent('himiko-native', { detail: {...} }).
 * Todo el estado se toca en el hilo principal; los métodos @JavascriptInterface solo encolan.
 */
class HimikoVoiceBridge(private val activity: Activity, private val webView: WebView) : TextToSpeech.OnInitListener {
    private val main = Handler(Looper.getMainLooper())

    private var recognizer: SpeechRecognizer? = null
    private var stopped = false
    private var pendingStart = false
    private var pendingLang = "es-ES"

    private var tts: TextToSpeech? = null
    private var ttsReady = false
    private var ttsGen = 0
    private var ttsTotal = 0
    private var ttsDone = 0
    private var pendingSpeech: Triple<String, Float, Float>? = null

    init {
        if (hasTtsService()) {
            main.post { tts = TextToSpeech(activity.applicationContext, this) }
        }
    }

    private fun hasTtsService(): Boolean =
        activity.packageManager
            .queryIntentServices(Intent(TextToSpeech.Engine.INTENT_ACTION_TTS_SERVICE), 0)
            .isNotEmpty()

    private fun emit(payload: JSONObject) {
        val js = "window.dispatchEvent(new CustomEvent('himiko-native', { detail: ${payload.toString()} }));"
        webView.post { webView.evaluateJavascript(js, null) }
    }

    private fun emitAsr(event: String, key: String? = null, value: String? = null) {
        val o = JSONObject().put("type", "asr").put("event", event)
        if (key != null && value != null) o.put(key, value)
        emit(o)
    }

    private fun emitTts(event: String) {
        emit(JSONObject().put("type", "tts").put("event", event))
    }

    @JavascriptInterface
    fun isSpeechRecognitionAvailable(): Boolean =
        SpeechRecognizer.isRecognitionAvailable(activity.applicationContext)

    @JavascriptInterface
    fun isTtsAvailable(): Boolean = hasTtsService()

    @JavascriptInterface
    fun startListening(lang: String) {
        main.post {
            if (activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                pendingStart = true
                pendingLang = lang.ifEmpty { "es-ES" }
                activity.requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), PERMISSION_REQUEST)
                return@post
            }
            startListeningInternal(lang.ifEmpty { "es-ES" })
        }
    }

    @JavascriptInterface
    fun stopListening() {
        main.post {
            pendingStart = false
            stopped = true
            try {
                recognizer?.stopListening()
            } catch (_: Exception) {
                destroyRecognizer()
                emitAsr("end")
            }
        }
    }

    /** La Activity reenvía aquí el resultado de requestPermissions. */
    fun onPermissionResult(requestCode: Int, grantResults: IntArray) {
        if (requestCode != PERMISSION_REQUEST) return
        main.post {
            if (!pendingStart) return@post
            pendingStart = false
            if (grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                startListeningInternal(pendingLang)
            } else {
                emitAsr("error", "code", "not-allowed")
                emitAsr("end")
            }
        }
    }

    private fun destroyRecognizer() {
        val r = recognizer
        recognizer = null
        if (r != null) {
            try {
                r.destroy()
            } catch (_: Exception) {
            }
        }
    }

    private fun startListeningInternal(lang: String) {
        destroyRecognizer()
        if (!SpeechRecognizer.isRecognitionAvailable(activity.applicationContext)) {
            emitAsr("error", "code", "service-not-allowed")
            emitAsr("end")
            return
        }
        stopped = false
        val rec = SpeechRecognizer.createSpeechRecognizer(activity.applicationContext)
        recognizer = rec
        rec.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) {}
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) {}
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() {}

            override fun onPartialResults(partialResults: Bundle?) {
                val t = partialResults?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()
                if (t.isNotEmpty()) emitAsr("partial", "text", t)
            }

            override fun onResults(results: Bundle?) {
                val t = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()
                emitAsr("final", "text", t)
                emitAsr("end")
                destroyRecognizer()
            }

            override fun onError(error: Int) {
                if (!stopped) {
                    val code = when (error) {
                        SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "no-speech"
                        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "not-allowed"
                        SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT, SpeechRecognizer.ERROR_SERVER -> "network"
                        SpeechRecognizer.ERROR_AUDIO -> "audio-capture"
                        SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "busy"
                        SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE -> "language-not-supported"
                        else -> "unknown"
                    }
                    emitAsr("error", "code", code)
                }
                emitAsr("end")
                destroyRecognizer()
            }

            override fun onEvent(eventType: Int, params: Bundle?) {}
        })
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_LANGUAGE, lang)
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_PREFERENCE, "es-ES")
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        }
        try {
            rec.startListening(intent)
        } catch (_: Exception) {
            emitAsr("error", "code", "unknown")
            emitAsr("end")
            destroyRecognizer()
        }
    }

    @JavascriptInterface
    fun speak(text: String, rate: Float, volume: Float) {
        main.post {
            if (tts == null || !ttsReady) {
                pendingSpeech = Triple(text, rate, volume)
                if (tts == null && hasTtsService()) {
                    tts = TextToSpeech(activity.applicationContext, this)
                } else if (tts != null && !ttsReady && !hasTtsService()) {
                    emitTts("error")
                }
                return@post
            }
            speakInternal(text, rate, volume)
        }
    }

    @JavascriptInterface
    fun stopSpeaking() {
        main.post {
            pendingSpeech = null
            ttsGen += 1
            try {
                tts?.stop()
            } catch (_: Exception) {
            }
        }
    }

    private fun speakInternal(text: String, rate: Float, volume: Float) {
        val engine = tts ?: run {
            emitTts("error")
            return
        }
        val chunks = chunkText(text)
        ttsGen += 1
        val gen = ttsGen
        if (chunks.isEmpty()) {
            emitTts("end")
            return
        }
        ttsTotal = chunks.size
        ttsDone = 0
        try {
            engine.stop()
            engine.setSpeechRate(rate.coerceIn(0.5f, 2.0f))
            engine.setPitch(1.0f)
            chunks.forEachIndexed { i, chunk ->
                val params = Bundle().apply {
                    putFloat(TextToSpeech.Engine.KEY_PARAM_VOLUME, volume.coerceIn(0.0f, 1.0f))
                }
                val mode = if (i == 0) TextToSpeech.QUEUE_FLUSH else TextToSpeech.QUEUE_ADD
                engine.speak(chunk, mode, params, "himiko:$gen:$i")
            }
        } catch (_: Exception) {
            emitTts("error")
        }
    }

    private fun chunkText(text: String): List<String> {
        val limit = 3200
        val out = ArrayList<String>()
        var rest = text.trim()
        while (rest.isNotEmpty()) {
            if (rest.length <= limit) {
                out.add(rest)
                break
            }
            var cut = rest.lastIndexOfAny(charArrayOf('.', '!', '?', '\n', ' '), limit)
            if (cut < limit / 2) cut = limit
            val piece = rest.substring(0, cut).trim()
            if (piece.isNotEmpty()) out.add(piece)
            rest = rest.substring(cut).trim()
        }
        return out
    }

    override fun onInit(status: Int) {
        if (status != TextToSpeech.SUCCESS) {
            ttsReady = false
            pendingSpeech = null
            emitTts("error")
            return
        }
        val engine = tts ?: return
        try {
            engine.language = Locale("es", "ES")
        } catch (_: Exception) {
        }
        engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
            override fun onStart(utteranceId: String?) {}

            override fun onDone(utteranceId: String?) {
                onTtsEvent(utteranceId, false)
            }

            @Deprecated("Deprecated in Java")
            override fun onError(utteranceId: String?) {
                onTtsEvent(utteranceId, true)
            }

            override fun onError(utteranceId: String?, errorCode: Int) {
                onTtsEvent(utteranceId, true)
            }

            override fun onStop(utteranceId: String?, interrupted: Boolean) {}
        })
        ttsReady = true
        val pending = pendingSpeech
        pendingSpeech = null
        if (pending != null) {
            speakInternal(pending.first, pending.second, pending.third)
        }
    }

    private fun onTtsEvent(utteranceId: String?, isError: Boolean) {
        val gen = utteranceId?.split(":")?.getOrNull(1)?.toIntOrNull() ?: return
        main.post {
            if (gen != ttsGen) return@post
            if (isError) {
                emitTts("error")
                return@post
            }
            ttsDone += 1
            if (ttsDone >= ttsTotal) emitTts("end")
        }
    }

    companion object {
        private const val PERMISSION_REQUEST = 7411
    }
}
