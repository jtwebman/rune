package dev.rune

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.widget.FrameLayout

/**
 * Shows one video on its own [SurfaceView] behind a transparent [RuneView], so the device's video
 * hardware puts it on screen and Rune only draws what lies over it.
 *
 * Old TV devices need this: without Vulkan Rune draws on the CPU, which cannot show video frames.
 * Players reach it through [RuneNativeVideoLayer].
 * An app opts in with `<meta-data android:name="dev.rune.video_layer" android:value="true" />` on
 * its activity, a transparent window and a page with no fill where the video goes. The video
 * covers the whole view, letterboxed. The newest player to start owns the layer.
 */
@SuppressLint("StaticFieldLeak") // [uninstall] clears the view with its activity.
internal object RuneVideoLayer : SurfaceHolder.Callback {
    interface Client {
        /** Main thread: [surface] is ready to show frames, or is gone when null. */
        fun onLayerSurface(surface: Surface?)
    }

    private const val KEY = "dev.rune.video_layer"
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var view: SurfaceView? = null
    private var client: Client? = null
    private var videoWidth = 0
    private var videoHeight = 0

    @Volatile var enabled = false
        private set

    fun requested(activity: Activity): Boolean = try {
        activity.packageManager
            .getActivityInfo(activity.componentName, PackageManager.GET_META_DATA)
            .metaData?.getBoolean(KEY, false) == true
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    /** Puts [content] above a new video view. Call before [runeView] is attached to a window. */
    fun install(activity: Activity, runeView: SurfaceView, content: View): View {
        runeView.setZOrderMediaOverlay(true)
        val video = SurfaceView(activity)
        video.visibility = View.GONE
        video.holder.addCallback(this)
        view = video
        enabled = true
        val frame = FrameLayout(activity)
        frame.addView(video, FrameLayout.LayoutParams(-1, -1, Gravity.CENTER))
        frame.addView(content, FrameLayout.LayoutParams(-1, -1))
        frame.addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
            if (r - l != or - ol || b - t != ob - ot) main.post { fit() }
        }
        if (client != null) video.visibility = View.VISIBLE
        return frame
    }

    fun uninstall(activity: Activity) {
        if (view?.context === activity) {
            view = null
            enabled = false
        }
    }

    fun context(): Context? = view?.context?.applicationContext

    /** Shows the layer for [next], which gets the surface as soon as there is one. */
    fun claim(next: Client) {
        main.post {
            client?.onLayerSurface(null)
            client = next
            val video = view ?: return@post
            video.visibility = View.VISIBLE
            val surface = video.holder.surface
            if (surface != null && surface.isValid) next.onLayerSurface(surface)
        }
    }

    fun resize(owner: Client, width: Int, height: Int) {
        main.post {
            if (client === owner) {
                videoWidth = width
                videoHeight = height
                fit()
            }
        }
    }

    /** Keeps the screensaver away while [owner] plays. */
    fun setPlaying(owner: Client, playing: Boolean) {
        main.post { if (client === owner) view?.keepScreenOn = playing }
    }

    fun release(old: Client) {
        main.post {
            if (client === old) {
                client = null
                view?.keepScreenOn = false
                view?.visibility = View.GONE
            }
        }
    }

    /** Sizes the view to the largest rectangle of the video's shape that fits its parent. */
    private fun fit() {
        val video = view ?: return
        val parent = video.parent as? View ?: return
        if (videoWidth <= 0 || videoHeight <= 0 || parent.width <= 0 || parent.height <= 0) return
        val scale = minOf(
            parent.width.toFloat() / videoWidth,
            parent.height.toFloat() / videoHeight,
        )
        val params = video.layoutParams
        val width = Math.round(videoWidth * scale)
        val height = Math.round(videoHeight * scale)
        if (params.width != width || params.height != height) {
            params.width = width
            params.height = height
            video.layoutParams = params
        }
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        if (holder === view?.holder) client?.onLayerSurface(holder.surface)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {}

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        if (holder === view?.holder) client?.onLayerSurface(null)
    }
}
