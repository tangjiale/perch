package com.self.workbench.perch_mobile

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.io.FileNotFoundException
import java.util.UUID

class AgentFileProvider : FileProvider() {
    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException("附件仅供读取")
        return super.openFile(uri, mode) ?: throw FileNotFoundException("附件不可读取")
    }

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int {
        throw SecurityException("附件仅供读取")
    }
}

internal fun previewAgentFile(activity: Activity, call: MethodCall, reply: MethodChannel.Result) {
    val name = call.argument<String>("name")
    val bytes = call.argument<ByteArray>("bytes")
    if (name.isNullOrBlank() || name == "." || name == ".." || '/' in name || '\\' in name ||
        bytes == null || bytes.size > 20 * 1024 * 1024) {
        reply.error("file", "附件不可读取", null)
        return
    }
    Thread {
        try {
            val cache = File(activity.cacheDir, "agent-previews")
            // 允许外部查看器延迟读取。下次预览时清理过期副本。
            cache.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - 86400000L }
                ?.forEach { it.deleteRecursively() }
            val dir = File(cache, UUID.randomUUID().toString())
            check(dir.mkdirs())
            val file = File(dir, name)
            file.writeBytes(bytes)
            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.agentfiles", file)
            val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
                ?: "application/octet-stream"
            activity.runOnUiThread {
                try {
                    val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime)
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    try {
                        if (mime == "application/vnd.android.package-archive") throw ActivityNotFoundException()
                        activity.startActivity(view)
                    } catch (_: ActivityNotFoundException) {
                        val share = Intent(Intent.ACTION_SEND).setType(mime)
                            .putExtra(Intent.EXTRA_STREAM, uri)
                            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        activity.startActivity(Intent.createChooser(share, "用其他应用打开"))
                    }
                    reply.success(null)
                } catch (_: Exception) {
                    reply.error("viewer", "无法打开附件", null)
                }
            }
        } catch (_: Exception) {
            activity.runOnUiThread { reply.error("file", "无法读取附件", null) }
        }
    }.start()
}
