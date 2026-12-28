package com.self.workbench.perch_mobile

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.content.pm.Signature
import android.net.Uri
import android.os.Build
import android.os.ParcelFileDescriptor
import android.provider.Settings
import android.system.Os
import androidx.core.content.FileProvider
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.io.FileNotFoundException
import java.util.concurrent.Executors

private const val APK_PATH = "updates/Perch.apk"
private const val APK_MIME = "application/vnd.android.package-archive"

// FileProvider 的 XML 只能限定目录，这里再限定唯一文件及只读访问。
class UpdateFileProvider : FileProvider() {
    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r" || uri.encodedPath != "/$APK_PATH") {
            throw FileNotFoundException("只允许读取栖点安装包")
        }
        return super.openFile(uri, mode) ?: throw FileNotFoundException("安装包不可读取")
    }

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int {
        throw SecurityException("安装包仅供读取")
    }
}

private class UpdateError(val code: String, val detail: String) : Exception(detail)

@Suppress("DEPRECATION")
private fun PackageInfo.buildNumber(): Long =
    if (Build.VERSION.SDK_INT >= 28) longVersionCode else versionCode.toLong()

@Suppress("DEPRECATION")
private fun PackageInfo.currentSigners(): Set<Signature> {
    // 严格比对当前签名者全集，不接受仅历史证书相同或只匹配一个签名者。
    val certificates = if (Build.VERSION.SDK_INT >= 28) signingInfo?.apkContentsSigners else signatures
    if (certificates.isNullOrEmpty()) throw UpdateError("signature", "无法读取应用签名")
    return certificates.toSet()
}

internal class UpdateChannel(
    private val activity: Activity,
    messenger: BinaryMessenger,
) : MethodChannel.MethodCallHandler {
    private val channel = MethodChannel(messenger, "perch/update")
    private val worker = Executors.newSingleThreadExecutor()
    private var pending: MethodChannel.Result? = null

    init {
        channel.setMethodCallHandler(this)
    }

    fun close() {
        channel.setMethodCallHandler(null)
        worker.shutdownNow()
        pending?.error("cancelled", "页面已关闭，未启动安装", null)
        pending = null
    }

    @Suppress("DEPRECATION")
    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "version" -> {
                try {
                    val installed = activity.packageManager.getPackageInfo(activity.packageName, 0)
                    val version = installed.versionName
                    if (version.isNullOrBlank()) {
                        result.error("version", "当前应用缺少版本名称", null)
                        return
                    }
                    result.success(mapOf("version" to version, "build" to activity.getString(R.string.perch_build_index)))
                } catch (_: Exception) {
                    result.error("version", "无法读取当前应用版本", null)
                }
            }
            "install" -> {
                val expected = (call.arguments as? Map<*, *>)?.get("version") as? String
                if (expected.isNullOrBlank()) {
                    result.error("argument", "请提供预期安装版本", null)
                    return
                }
                if (pending != null) {
                    result.error("busy", "正在校验安装包，请稍候", null)
                    return
                }
                pending = result
                // 解析并校验整个 APK 可能耗时，系统界面只在主线程调起。
                worker.execute {
                    val checked = try {
                        Result.success(verify(expected))
                    } catch (e: UpdateError) {
                        Result.failure(e)
                    } catch (_: Exception) {
                        Result.failure(UpdateError("invalid", "无法验证安装包，请重新下载"))
                    }
                    activity.runOnUiThread {
                        if (pending !== result) return@runOnUiThread
                        pending = null
                        try {
                            val file = checked.getOrThrow()
                            if (activity.isFinishing || activity.isDestroyed) {
                                throw UpdateError("cancelled", "页面已关闭，未启动安装")
                            }
                            result.success(openInstaller(file))
                        } catch (e: UpdateError) {
                            result.error(e.code, e.detail, null)
                        } catch (_: Exception) {
                            result.error("installer", "无法打开系统安装界面，请检查安装权限和系统设置", null)
                        }
                    }
                }
            }
            else -> result.notImplemented()
        }
    }

    @Suppress("DEPRECATION")
    private fun verify(expected: String): File {
        val apk = File(activity.cacheDir.canonicalFile, APK_PATH)
        if (!apk.isFile || apk.canonicalFile != apk || apk.length() == 0L) {
            throw UpdateError("missing", "安装包不存在或路径无效，请重新下载")
        }
        val before = Os.stat(apk.path)
        val flags = if (Build.VERSION.SDK_INT >= 28) {
            PackageManager.GET_SIGNING_CERTIFICATES
        } else {
            PackageManager.GET_SIGNATURES
        }
        val manager = activity.packageManager
        val installed = manager.getPackageInfo(activity.packageName, flags)
        val update = manager.getPackageArchiveInfo(apk.path, flags)
            ?: throw UpdateError("invalid", "安装包损坏或无法解析，请重新下载")
        if (update.packageName != installed.packageName) {
            throw UpdateError("package", "安装包与当前应用的包名不一致")
        }
        if (update.versionName != expected) {
            throw UpdateError("version", "安装包版本与所选版本不一致")
        }
        if (update.buildNumber() <= installed.buildNumber()) {
            throw UpdateError("build", "安装包构建号必须高于当前版本")
        }
        if (installed.currentSigners() != update.currentSigners()) {
            throw UpdateError("signature", "安装包签名与当前应用不一致")
        }
        val after = Os.stat(apk.path)
        if (before.st_dev != after.st_dev || before.st_ino != after.st_ino ||
            before.st_size != after.st_size || before.st_mtime != after.st_mtime
        ) {
            throw UpdateError("changed", "校验期间安装包已变化，请重新下载")
        }
        return apk
    }

    @Suppress("DEPRECATION")
    private fun openInstaller(apk: File): String {
        val manager = activity.packageManager
        if (Build.VERSION.SDK_INT >= 26 && !manager.canRequestPackageInstalls()) {
            activity.startActivity(Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.fromParts("package", activity.packageName, null),
            ))
            return "permission"
        }
        val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.update", apk)
        val intent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, APK_MIME)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val installer = manager.queryIntentActivities(
            intent, PackageManager.MATCH_SYSTEM_ONLY or PackageManager.MATCH_DEFAULT_ONLY,
        ).firstOrNull { it.activityInfo.exported }?.activityInfo
            ?: throw UpdateError("installer", "未找到可用的系统安装程序")
        intent.setClassName(installer.packageName, installer.name)
        activity.startActivity(intent)
        return "opened"
    }
}
