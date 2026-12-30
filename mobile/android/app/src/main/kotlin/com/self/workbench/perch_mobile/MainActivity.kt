package com.self.workbench.perch_mobile

import android.Manifest
import android.app.*
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.ResultReceiver
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    private var fileResult: MethodChannel.Result? = null
    private var permissionResult: MethodChannel.Result? = null
    private var channel: MethodChannel? = null
    private var updates: UpdateChannel? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "perch/agent-files")
            .setMethodCallHandler { call, reply ->
                if (call.method == "preview") {
                    previewAgentFile(this, call, reply)
                    return@setMethodCallHandler
                }
                if (call.method != "pick") return@setMethodCallHandler reply.notImplemented()
                if (fileResult != null) return@setMethodCallHandler reply.error("busy", "正在选择文件", null)
                fileResult = reply
                try {
                    startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = "*/*"
                    }, 7031)
                } catch (_: RuntimeException) {
                    fileResult = null
                    reply.error("picker", "无法打开文件选择器", null)
                }
            }
        updates = UpdateChannel(this, flutterEngine.dartExecutor.binaryMessenger)
        val bridge = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "perch/recorder")
        channel = bridge
        RecordingService.bridge = bridge
        bridge.setMethodCallHandler { call, result ->
            val intent = Intent(this, RecordingService::class.java)
                .setAction(call.method)
                .putExtra("id", call.argument<String>("id"))
                .putExtra("seconds", call.argument<Int>("seconds") ?: 0)
                .putExtra("paused", call.argument<Boolean>("paused") ?: false)
            when (call.method) {
                "settings" -> {
                    val settings = Intent(
                        android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        android.net.Uri.fromParts("package", packageName, null)
                    )
                    result.success(runCatching { startActivity(settings) }.isSuccess)
                    return@setMethodCallHandler
                }
                "prepare" -> if (Build.VERSION.SDK_INT >= 33 &&
                    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                    permissionResult = result
                    requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 7021)
                    return@setMethodCallHandler
                }
                "start" -> {
                    // 系统受理启动和麦克风前台服务真正就绪是两个时刻。
                    val ready = object : ResultReceiver(Handler(Looper.getMainLooper())) {
                        override fun onReceiveResult(code: Int, data: Bundle?) {
                            if (code == RESULT_OK) {
                                result.success(data?.getBoolean("controls") == true)
                            } else {
                                result.error("foreground", "无法启动后台录音服务", null)
                            }
                        }
                    }
                    intent.putExtra("ready", ready)
                    try {
                        val service = if (Build.VERSION.SDK_INT >= 26) {
                            startForegroundService(intent)
                        } else startService(intent)
                        if (service == null) ready.send(RESULT_CANCELED, null)
                    } catch (_: RuntimeException) {
                        ready.send(RESULT_CANCELED, null)
                    }
                    return@setMethodCallHandler
                }
                "update", "heartbeat" -> startService(intent)
                "reset", "stop" -> stopService(intent)
                else -> return@setMethodCallHandler result.notImplemented()
            }
            result.success(null)
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode != 7031) return super.onActivityResult(requestCode, resultCode, data)
        val reply = fileResult ?: return
        fileResult = null
        val uri = data?.data
        if (resultCode != RESULT_OK || uri?.scheme != "content") return reply.success(null)
        Thread {
            try {
                val field = android.provider.OpenableColumns.DISPLAY_NAME
                val name = contentResolver.query(uri, arrayOf(field), null, null, null)?.use {
                    if (it.moveToFirst()) it.getString(0) else null
                } ?: "attachment.bin"
                val output = java.io.ByteArrayOutputStream()
                contentResolver.openInputStream(uri)?.use { input ->
                    val buf = ByteArray(65536)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        require(output.size() + n <= 20 * 1024 * 1024)
                        output.write(buf, 0, n)
                    }
                }
                require(output.size() > 0)
                val bytes = output.toByteArray()
                runOnUiThread { reply.success(mapOf("name" to name, "bytes" to bytes)) }
            } catch (_: Exception) {
                runOnUiThread { reply.error("file", "请选择 20 MB 以内的可读非空文件", null) }
            }
        }.start()
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<out String>, results: IntArray) {
        if (code == 7021) {
            permissionResult?.success(null)
            permissionResult = null
        } else super.onRequestPermissionsResult(code, permissions, results)
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        updates?.close()
        updates = null
        if (RecordingService.bridge === channel) {
            RecordingService.bridge = null
            stopService(Intent(this, RecordingService::class.java))
        }
        channel?.setMethodCallHandler(null)
        super.cleanUpFlutterEngine(flutterEngine)
    }
}

class RecordingService : Service() {
    companion object {
        var bridge: MethodChannel? = null
        private const val CHANNEL = "perch_record"
        private const val FLAGS = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    }
    private var session: String? = null
    private var recording = false
    private val cpu by lazy {
        getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Perch:MeetingCapture")
            .apply { setReferenceCounted(false) }
    }

    // 仅维持 CPU 处理音频，不点亮屏幕。以真实采样进度续期，采集卡住也会到期。
    private fun capture(active: Boolean) {
        recording = active
        if (active) cpu.acquire(5 * 60_000L)
        else if (cpu.isHeld) cpu.release()
    }

    override fun onDestroy() {
        capture(false)
        session = null
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        @Suppress("DEPRECATION")
        val ready = intent?.getParcelableExtra<ResultReceiver>("ready")
        val id = intent?.getStringExtra("id")
        if (id.isNullOrEmpty() || bridge == null || intent == null) {
            ready?.send(Activity.RESULT_CANCELED, null)
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (intent.action == "start") session = id
        if (session != id) {
            if (session == null) stopSelf(startId)
            return START_NOT_STICKY
        }
        when (val action = intent.action) {
            "pause", "resume", "stop" -> bridge?.invokeMethod(action, id)
            "heartbeat" -> if (recording) capture(true)
            "start", "update" -> {
                val paused = intent.getBooleanExtra("paused", false)
                val seconds = intent.getIntExtra("seconds", 0)
                try {
                    showControls(id, paused, seconds)
                    capture(!paused)
                    val manager = getSystemService(NotificationManager::class.java)
                    val visible = (Build.VERSION.SDK_INT < 24 || manager.areNotificationsEnabled()) &&
                        (Build.VERSION.SDK_INT < 26 ||
                            manager.getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE)
                    ready?.send(Activity.RESULT_OK, Bundle().apply { putBoolean("controls", visible) })
                } catch (_: RuntimeException) {
                    ready?.send(Activity.RESULT_CANCELED, null)
                    if (action == "start") {
                        capture(false)
                        stopSelf(startId)
                    }
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun showControls(id: String, paused: Boolean, seconds: Int) {
        val builder = if (Build.VERSION.SDK_INT >= 26) {
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "会议录音", NotificationManager.IMPORTANCE_LOW))
            Notification.Builder(this, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        fun button(action: String, title: String): Notification.Action {
            val command = Intent(this, RecordingService::class.java)
                .setAction(action).putExtra("id", id)
                .setData(android.net.Uri.parse("perch-record://action/$id"))
            return Notification.Action.Builder(null as android.graphics.drawable.Icon?, title,
                PendingIntent.getService(this, 0, command, FLAGS)).build()
        }
        val open = Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val elapsed = "%02d:%02d:%02d".format(seconds / 3600, seconds / 60 % 60, seconds % 60)
        builder.setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setContentTitle(if (paused) "录音已暂停 · $elapsed" else "会议录音中")
            .setContentIntent(PendingIntent.getActivity(this, 0, open, FLAGS))
            .setOngoing(true).setOnlyAlertOnce(true).setVisibility(Notification.VISIBILITY_PUBLIC)
            .setWhen(System.currentTimeMillis() - seconds * 1000L)
            .setShowWhen(!paused).setUsesChronometer(!paused)
            .addAction(if (paused) button("resume", "继续") else button("pause", "暂停"))
            .addAction(button("stop", "结束"))
        if (Build.VERSION.SDK_INT >= 31) {
            builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        }
        startForeground(7022, builder.build())
    }
}
