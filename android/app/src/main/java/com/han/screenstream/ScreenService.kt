package com.han.screenstream

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import java.util.concurrent.TimeUnit

/**
 * Tangkap layar -> encode H.264 -> kirim ke relay lewat WebSocket.
 * Paket: byte 0 = tipe (0 config, 1 keyframe, 2 delta) + data Annex-B.
 */
class ScreenService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private val client = OkHttpClient.Builder()
        .pingInterval(15, TimeUnit.SECONDS)
        .build()

    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var codec: MediaCodec? = null
    private var socket: WebSocket? = null
    private var worker: Thread? = null

    @Volatile private var active = false
    @Volatile private var connected = false
    @Volatile private var needKey = true
    @Volatile private var configPacket: ByteArray? = null
    @Volatile private var wantKey = false

    private var wsUrl = ""

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val cmd = intent ?: return START_NOT_STICKY
        when (cmd.action) {
            ACTION_STOP -> {
                stopAll()
                return START_NOT_STICKY
            }
            ACTION_START -> {
                if (active) return START_NOT_STICKY
                startForegroundCompat()
                val resultCode = cmd.getIntExtra("resultCode", 0)
                val data: Intent? = if (Build.VERSION.SDK_INT >= 33) {
                    cmd.getParcelableExtra("data", Intent::class.java)
                } else {
                    @Suppress("DEPRECATION") cmd.getParcelableExtra<Intent>("data")
                }
                val server = cmd.getStringExtra("server")?.trimEnd('/') ?: ""
                val room = cmd.getStringExtra("room") ?: ""
                if (data == null || server.isEmpty() || room.isEmpty()) {
                    stopAll()
                    return START_NOT_STICKY
                }
                wsUrl = "$server/ws/$room?role=send"
                try {
                    startCapture(resultCode, data)
                    running = true
                    active = true
                    connect()
                    worker = Thread { encodeLoop() }.also { it.start() }
                } catch (e: Exception) {
                    stopAll()
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun startForegroundCompat() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL, "Screen Stream", NotificationManager.IMPORTANCE_LOW)
        )
        val stopIntent = PendingIntent.getService(
            this, 0,
            Intent(this, ScreenService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE
        )
        val notif = Notification.Builder(this, CHANNEL)
            .setContentTitle("Share screen jalan")
            .setContentText("Ketuk Stop untuk berhenti")
            .setSmallIcon(android.R.drawable.ic_menu_camera)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Stop", stopIntent).build())
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(1, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } else {
            startForeground(1, notif)
        }
    }

    private fun startCapture(resultCode: Int, data: Intent) {
        val mpm = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val p = mpm.getMediaProjection(resultCode, data)
        // Android 14: callback wajib ada sebelum createVirtualDisplay.
        p.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() {
                main.post { stopAll() }
            }
        }, main)
        projection = p

        val dm = resources.displayMetrics
        val scale = minOf(1f, 1280f / maxOf(dm.widthPixels, dm.heightPixels))
        val w = maxOf(16, ((dm.widthPixels * scale).toInt() / 16) * 16)
        val h = maxOf(16, ((dm.heightPixels * scale).toInt() / 16) * 16)

        val fmt = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, 3_000_000)
            setInteger(MediaFormat.KEY_FRAME_RATE, 30)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
            setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_VBR)
            // Layar diam: ulang frame terakhir supaya viewer tidak beku.
            setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 200_000L)
        }
        val c = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        c.configure(fmt, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        val surface = c.createInputSurface()
        c.start()
        codec = c
        display = p.createVirtualDisplay(
            "screenstream", w, h, dm.densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, surface, null, null
        )
    }

    private fun connect() {
        if (!active) return
        val req = Request.Builder().url(wsUrl).build()
        socket = client.newWebSocket(req, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                connected = true
                configPacket?.let { webSocket.send(it.toByteString()) }
                needKey = true
                wantKey = true
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                if (text == "key") {
                    configPacket?.let { webSocket.send(it.toByteString()) }
                    needKey = true
                    wantKey = true
                }
            }

            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {}

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                connected = false
                retry()
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                connected = false
                retry()
            }
        })
    }

    private fun retry() {
        if (active) main.postDelayed({ connect() }, 2000)
    }

    private fun encodeLoop() {
        val info = MediaCodec.BufferInfo()
        while (active) {
            val c = codec ?: break
            try {
                if (wantKey) {
                    wantKey = false
                    c.setParameters(Bundle().apply {
                        putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
                    })
                }
                val i = c.dequeueOutputBuffer(info, 100_000)
                if (i < 0) continue
                val buf = c.getOutputBuffer(i)
                var pkt: ByteArray? = null
                if (buf != null && info.size > 0) {
                    val type = when {
                        info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0 -> 0
                        info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0 -> 1
                        else -> 2
                    }
                    pkt = ByteArray(info.size + 1)
                    pkt[0] = type.toByte()
                    buf.position(info.offset)
                    buf.limit(info.offset + info.size)
                    buf.get(pkt, 1, info.size)
                }
                c.releaseOutputBuffer(i, false)
                if (pkt != null) sendPacket(pkt)
            } catch (e: Exception) {
                if (active) continue else break
            }
        }
    }

    private fun sendPacket(pkt: ByteArray) {
        val type = pkt[0].toInt()
        if (type == 0) configPacket = pkt
        val ws = socket ?: return
        if (!connected) return
        if (ws.queueSize() > 1_500_000L) {
            // Jaringan lambat: buang frame, tunggu keyframe baru.
            if (type == 2) {
                needKey = true
                wantKey = true
                return
            }
        }
        if (needKey && type == 2) return
        if (type == 1) needKey = false
        ws.send(pkt.toByteString())
    }

    private fun stopAll() {
        active = false
        running = false
        connected = false
        main.removeCallbacksAndMessages(null)
        try { socket?.close(1000, "bye") } catch (_: Exception) {}
        socket = null
        if (worker != null && worker !== Thread.currentThread()) {
            try { worker?.join(500) } catch (_: Exception) {}
        }
        worker = null
        try { display?.release() } catch (_: Exception) {}
        display = null
        try { codec?.stop() } catch (_: Exception) {}
        try { codec?.release() } catch (_: Exception) {}
        codec = null
        val p = projection
        projection = null
        try { p?.stop() } catch (_: Exception) {}
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        if (active) stopAll()
        running = false
        super.onDestroy()
    }

    companion object {
        const val ACTION_START = "com.han.screenstream.START"
        const val ACTION_STOP = "com.han.screenstream.STOP"
        private const val CHANNEL = "stream"

        @Volatile
        var running = false
    }
}
