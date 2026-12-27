package com.self.workbench.perch_mobile

import android.Manifest
import android.app.*
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.IBinder
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    private var permissionResult: MethodChannel.Result? = null
    private var channel: MethodChannel? = null
    private var updates: UpdateChannel? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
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
                "prepare" -> if (Build.VERSION.SDK_INT >= 33 &&
                    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                    permissionResult = result
                    requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 7021)
                    return@setMethodCallHandler
                }
                "start" -> if (Build.VERSION.SDK_INT >= 26) startForegroundService(intent) else startService(intent)
                "update" -> startService(intent)
                "reset", "stop" -> stopService(intent)
                else -> return@setMethodCallHandler result.notImplemented()
            }
            result.success(null)
        }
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
        if (RecordingService.bridge === channel) RecordingService.bridge = null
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
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val id = intent?.getStringExtra("id") ?: return START_NOT_STICKY
        if (intent.action == "start") session = id
        if (session == null || bridge == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (session != id) return START_NOT_STICKY
        when (val action = intent.action) {
            "pause", "resume", "stop" -> bridge?.invokeMethod(action, id)
            "start", "update" -> {
                val paused = intent.getBooleanExtra("paused", false)
                val seconds = intent.getIntExtra("seconds", 0)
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
                val notification = builder.setSmallIcon(android.R.drawable.ic_btn_speak_now)
                    .setContentTitle(if (paused) "录音已暂停 · $elapsed" else "会议录音中")
                    .setContentIntent(PendingIntent.getActivity(this, 0, open, FLAGS))
                    .setOngoing(true).setOnlyAlertOnce(true).setVisibility(Notification.VISIBILITY_PUBLIC)
                    .setWhen(System.currentTimeMillis() - seconds * 1000L)
                    .setShowWhen(!paused).setUsesChronometer(!paused)
                    .addAction(if (paused) button("resume", "继续") else button("pause", "暂停"))
                    .addAction(button("stop", "结束")).build()
                startForeground(7022, notification)
            }
        }
        return START_NOT_STICKY
    }
}
