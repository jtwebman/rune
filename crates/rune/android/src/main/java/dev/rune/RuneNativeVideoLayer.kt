package dev.rune

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import android.view.Surface
import android.view.WindowManager

/**
 * Lends [RuneVideoLayer] and audio focus to a player written in Rust: the Java half of
 * `rune::android::video_layer`. Rust knows this object, and is told of changes, by [handle].
 */
internal class RuneNativeVideoLayer private constructor(
    private val handle: Long,
    context: Context,
) : RuneVideoLayer.Client, AudioManager.OnAudioFocusChangeListener, Choreographer.FrameCallback {
    private val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private val focus = RuneAudioFocus.build(
        AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
            .build(),
        this,
    )

    private val main = Handler(Looper.getMainLooper())

    @Suppress("DEPRECATION")
    private val display =
        (context.getSystemService(Context.WINDOW_SERVICE) as WindowManager).defaultDisplay
    private val askForFrame = Runnable { Choreographer.getInstance().postFrameCallback(this) }

    fun resize(width: Int, height: Int) = RuneVideoLayer.resize(this, width, height)

    /** While playing, the screen stays on and Rust hears when it refreshes. */
    fun setPlaying(playing: Boolean) {
        RuneVideoLayer.setPlaying(this, playing)
        main.removeCallbacks(askForFrame)
        if (playing) main.post(askForFrame)
    }

    /** Once in a while is enough, as a screen keeps its pace. */
    override fun doFrame(frameTimeNanos: Long) {
        nativeRefresh(handle, frameTimeNanos, display.refreshRate)
        main.removeCallbacks(askForFrame)
        main.postDelayed(askForFrame, 500)
    }

    fun requestFocus(): Boolean =
        RuneAudioFocus.request(audio, focus, this) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED

    fun abandonFocus() = RuneAudioFocus.abandon(audio, focus, this)

    fun close() {
        abandonFocus()
        RuneVideoLayer.release(this)
        main.post {
            main.removeCallbacks(askForFrame)
            Choreographer.getInstance().removeFrameCallback(this)
        }
    }

    override fun onLayerSurface(surface: Surface?) = nativeSurface(handle, surface)

    override fun onAudioFocusChange(change: Int) = nativeFocus(handle, change)

    companion object {
        /** Null when the activity has no video layer. */
        @JvmStatic
        fun open(handle: Long): RuneNativeVideoLayer? {
            val context = RuneVideoLayer.context() ?: return null
            return RuneNativeVideoLayer(handle, context).also { RuneVideoLayer.claim(it) }
        }

        @JvmStatic
        private external fun nativeSurface(handle: Long, surface: Surface?)

        @JvmStatic
        private external fun nativeRefresh(handle: Long, nanos: Long, rate: Float)

        @JvmStatic
        private external fun nativeFocus(handle: Long, change: Int)
    }
}
