package com.han.screenstream

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import kotlin.random.Random

class MainActivity : Activity() {
    private lateinit var serverInput: EditText
    private lateinit var roomInput: EditText
    private lateinit var regenBtn: TextView
    private lateinit var startBtn: Button
    private lateinit var pill: TextView
    private lateinit var hint: TextView

    private var errorMsg: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)

        serverInput = findViewById(R.id.server_input)
        roomInput = findViewById(R.id.room_input)
        regenBtn = findViewById(R.id.regen_btn)
        startBtn = findViewById(R.id.start_btn)
        pill = findViewById(R.id.status_pill)
        hint = findViewById(R.id.hint_text)

        val prefs = getSharedPreferences("cfg", Context.MODE_PRIVATE)
        serverInput.setText(prefs.getString("server", "ws://"))
        roomInput.setText(prefs.getString("room", newRoom()))

        regenBtn.setOnClickListener {
            if (!ScreenService.running) roomInput.setText(newRoom())
        }
        startBtn.setOnClickListener { onToggle() }
    }

    override fun onResume() {
        super.onResume()
        refreshUi()
    }

    private fun newRoom() = Random.nextInt(100000, 999999).toString()

    private fun refreshUi() {
        val live = ScreenService.running
        val err = errorMsg

        pill.text = if (live) "Siaran" else "Siap"
        pill.setBackgroundResource(if (live) R.drawable.pill_live else R.drawable.pill_idle)
        pill.setTextColor(getColor(if (live) R.color.accent else R.color.muted))
        pill.setCompoundDrawablesRelativeWithIntrinsicBounds(
            if (live) R.drawable.dot_live else R.drawable.dot_idle, 0, 0, 0
        )

        startBtn.text = if (live) "Hentikan" else "Mulai siaran"
        startBtn.setBackgroundResource(if (live) R.drawable.btn_stop else R.drawable.btn_primary)
        startBtn.setTextColor(getColor(if (live) R.color.danger else R.color.on_accent))

        for (v in listOf(serverInput, roomInput)) {
            v.isEnabled = !live
            v.alpha = if (live) 0.5f else 1f
        }
        regenBtn.isEnabled = !live
        regenBtn.alpha = if (live) 0.4f else 1f

        if (err != null) {
            hint.text = err
            hint.setTextColor(getColor(R.color.danger))
        } else {
            hint.setTextColor(getColor(R.color.muted))
            hint.text = if (live) {
                "Layar dikirim ke room ${roomInput.text}.\nBuka Screen Viewer di Windows dengan kode yang sama."
            } else {
                "Buka Screen Viewer di Windows, lalu isi server dan kode room yang sama."
            }
        }
    }

    private fun onToggle() {
        errorMsg = null
        if (ScreenService.running) {
            startService(Intent(this, ScreenService::class.java).setAction(ScreenService.ACTION_STOP))
            startBtn.postDelayed({ refreshUi() }, 300)
            return
        }
        val server = serverInput.text.toString().trim()
        val room = roomInput.text.toString().trim()
        if (!(server.startsWith("ws://") || server.startsWith("wss://")) || server.length < 8) {
            errorMsg = "Alamat server harus diawali ws:// atau wss://"
            refreshUi()
            return
        }
        if (!Regex("[A-Za-z0-9_-]{1,32}").matches(room)) {
            errorMsg = "Kode room: huruf, angka, - atau _ (maksimal 32)."
            refreshUi()
            return
        }
        getSharedPreferences("cfg", Context.MODE_PRIVATE).edit()
            .putString("server", server).putString("room", room).apply()

        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 2)
        }
        val mpm = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        startActivityForResult(mpm.createScreenCaptureIntent(), REQ_CAPTURE)
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ_CAPTURE) return
        if (resultCode != RESULT_OK || data == null) {
            errorMsg = "Izin share screen ditolak."
            return
        }
        val svc = Intent(this, ScreenService::class.java)
            .setAction(ScreenService.ACTION_START)
            .putExtra("resultCode", resultCode)
            .putExtra("data", data)
            .putExtra("server", serverInput.text.toString().trim())
            .putExtra("room", roomInput.text.toString().trim())
        startForegroundService(svc)
        startBtn.postDelayed({ refreshUi() }, 500)
    }

    companion object {
        private const val REQ_CAPTURE = 1
    }
}
