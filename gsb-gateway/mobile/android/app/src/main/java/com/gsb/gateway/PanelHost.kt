package com.gsb.gateway

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.net.VpnService
import android.os.Handler
import android.os.Looper
import org.json.JSONArray
import org.json.JSONObject
import java.lang.ref.WeakReference
import java.util.concurrent.CompletableFuture

/**
 * What the Rune screens (gsb-gateway/panel, libgsbpanel.so) need from Android:
 * the VPN and its consent, the app list, the QR scanner and links. Rust calls
 * [call] from its own threads, never from the UI thread.
 */
object PanelHost {
    const val REQ_VPN = 1
    const val REQ_SCAN = 2

    private val main = Handler(Looper.getMainLooper())
    private var activity = WeakReference<MainActivity>(null)
    @Volatile private var visible = false
    @Volatile private var scan: CompletableFuture<String>? = null

    /** Hands this class to Rust, which cannot look it up by name later. */
    @JvmStatic
    private external fun attach()

    /** Before Rune starts: its first screen already asks [call]. */
    fun create(a: MainActivity) {
        activity = WeakReference(a)
        System.loadLibrary("gsbpanel")
        attach()
    }

    fun show(a: MainActivity) {
        activity = WeakReference(a)
        visible = true
    }

    fun hide() {
        visible = false
    }

    /** True if the result was one of ours. */
    fun onResult(a: Activity, request: Int, result: Int, data: Intent?): Boolean {
        val ok = result == Activity.RESULT_OK
        when (request) {
            REQ_VPN -> if (ok) GsbVpnService.start(a) else GsbVpnService.State.error = "VPN izni verilmedi"
            REQ_SCAN -> scan?.complete(data?.getStringExtra(ScanActivity.RESULT).orEmpty())
            else -> return false
        }
        return true
    }

    @JvmStatic
    fun call(cmd: String, arg: String): String {
        val a = activity.get() ?: return ""
        val prefs = Prefs(a)
        return when (cmd) {
            "visible" -> flag(visible)
            "notice" -> flag(prefs.acceptedNotice)
            "accept_notice" -> { prefs.acceptedNotice = true; "" }
            "boot" -> flag(Gateway.ensure(a.applicationContext))
            "status" -> status(prefs)
            "vpn" -> { vpn(a, arg == "1"); "" }
            "apps" -> apps(a, prefs)
            "exclude" -> { exclude(a, prefs, JSONObject(arg)); "" }
            "scan" -> scan(a)
            "url" -> { openExternal(a, arg); "" }
            else -> ""
        }
    }

    private fun flag(v: Boolean) = if (v) "1" else "0"

    private fun status(prefs: Prefs): String {
        val s = GsbVpnService.State
        return JSONObject()
            .put("running", s.running)
            .put("starting", s.starting)
            .put("udp", s.udp)
            .put("error", s.error)
            .put("tx", if (s.running) Core.tx() else 0)
            .put("rx", if (s.running) Core.rx() else 0)
            .put("excluded", prefs.excluded.size)
            .put("private_dns_strict", NetInfo.privateDnsStrict)
            .toString()
    }

    private fun vpn(a: MainActivity, enable: Boolean) {
        GsbVpnService.State.error = ""
        if (!enable) return GsbVpnService.stop(a)
        main.post {
            val ask = VpnService.prepare(a)
            @Suppress("DEPRECATION")
            if (ask != null) a.startActivityForResult(ask, REQ_VPN) else GsbVpnService.start(a)
        }
        // The next status should already say "connecting".
        Thread.sleep(300)
    }

    /** Launchable apps with their exclusion state, sorted by name. */
    private fun apps(a: Activity, prefs: Prefs): String {
        val pm = a.packageManager
        val excluded = prefs.excluded
        val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val out = JSONArray()
        pm.queryIntentActivities(launcher, 0)
            .map { it.activityInfo.packageName to it.loadLabel(pm).toString() }
            .filter { it.first != a.packageName }
            .distinctBy { it.first }
            .sortedBy { it.second.lowercase() }
            .forEach { (pkg, label) -> out.put(JSONObject().put("pkg", pkg).put("label", label).put("excluded", pkg in excluded)) }
        return out.toString()
    }

    /** Takes effect on the next connect; reconnects now if the VPN is up. */
    @Synchronized
    private fun exclude(a: MainActivity, prefs: Prefs, arg: JSONObject) {
        val pkg = arg.getString("pkg")
        prefs.excluded = if (arg.getBoolean("excluded")) prefs.excluded + pkg else prefs.excluded - pkg
        // One reconnect after the last of several taps.
        main.removeCallbacks(reconnect)
        main.postDelayed(reconnect, 1500)
    }

    private val reconnect = Runnable {
        val app = activity.get()?.applicationContext ?: return@Runnable
        if (!GsbVpnService.State.running) return@Runnable
        GsbVpnService.stop(app)
        main.postDelayed({ GsbVpnService.start(app) }, 1500)
    }

    /** Waits for the scanner: the code, "" if it was closed, "!why" if it failed. */
    private fun scan(a: MainActivity): String {
        val result = CompletableFuture<String>()
        scan?.complete("")
        scan = result
        main.post {
            @Suppress("DEPRECATION")
            runCatching { a.startActivityForResult(Intent(a, ScanActivity::class.java), REQ_SCAN) }
                .onFailure { result.complete("!Kamera açılamadı; kodu yapıştırabilirsin.") }
        }
        return result.get()
    }

    private fun openExternal(a: Activity, url: String) {
        if (!url.startsWith("https://")) return
        runCatching { a.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
    }
}
