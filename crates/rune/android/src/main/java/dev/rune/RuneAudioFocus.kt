package dev.rune

import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build

/** Audio focus for media playback, through the older calls before API 26. */
@Suppress("DEPRECATION")
internal object RuneAudioFocus {
    /** The request to pass to [request] and [abandon], or null before API 26. */
    fun build(attributes: AudioAttributes, listener: AudioManager.OnAudioFocusChangeListener): Any? =
        if (Build.VERSION.SDK_INT >= 26) Api26.build(attributes, listener) else null

    fun request(am: AudioManager, request: Any?, listener: AudioManager.OnAudioFocusChangeListener): Int =
        if (Build.VERSION.SDK_INT >= 26) {
            Api26.request(am, request)
        } else {
            am.requestAudioFocus(listener, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN)
        }

    fun abandon(am: AudioManager, request: Any?, listener: AudioManager.OnAudioFocusChangeListener) {
        if (Build.VERSION.SDK_INT >= 26) Api26.abandon(am, request) else am.abandonAudioFocus(listener)
    }

    /** Kept apart so older devices never load `AudioFocusRequest`. */
    private object Api26 {
        fun build(attributes: AudioAttributes, listener: AudioManager.OnAudioFocusChangeListener): Any =
            AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(attributes)
                .setWillPauseWhenDucked(false)
                .setOnAudioFocusChangeListener(listener)
                .build()

        fun request(am: AudioManager, request: Any?): Int =
            am.requestAudioFocus(request as AudioFocusRequest)

        fun abandon(am: AudioManager, request: Any?) {
            (request as? AudioFocusRequest)?.let { am.abandonAudioFocusRequest(it) }
        }
    }
}
