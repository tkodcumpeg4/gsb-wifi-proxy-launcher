package com.gsb.gateway

import android.Manifest
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import dev.rune.RuneActivity
import dev.rune.RuneView

/**
 * The app's one window. Rune draws all of it (gsb-gateway/panel, phone.rs);
 * [PanelHost] answers what only Android can.
 */
class MainActivity : RuneActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        PanelHost.create(this)
        super.onCreate(savedInstanceState)
        // The space theme is dark whatever the system uses: light status icons.
        runeView.setColorScheme(RuneView.COLOR_SCHEME_DARK)
        // Rune draws with Vulkan only; without it the window would just stay dark.
        if (!packageManager.hasSystemFeature(PackageManager.FEATURE_VULKAN_HARDWARE_VERSION)) {
            AlertDialog.Builder(this)
                .setMessage("Bu telefon Vulkan desteklemiyor; uygulamanın ekranı çizilemeyebilir.")
                .setPositiveButton("Tamam", null)
                .show()
        }
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_NOTIFY)
        }
    }

    override fun onStart() {
        super.onStart()
        PanelHost.show(this)
    }

    override fun onStop() {
        PanelHost.hide()
        super.onStop()
    }

    @Suppress("DEPRECATION")
    @Deprecated("Activity result API without AndroidX")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (!PanelHost.onResult(this, requestCode, resultCode, data)) super.onActivityResult(requestCode, resultCode, data)
    }

    companion object {
        private const val REQ_NOTIFY = 3
    }
}
