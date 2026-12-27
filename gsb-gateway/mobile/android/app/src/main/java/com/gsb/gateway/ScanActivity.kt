package com.gsb.gateway

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.Image
import android.media.ImageReader
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.Size
import android.view.Gravity
import android.view.Surface
import android.view.TextureView
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.FrameLayout
import android.widget.TextView
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/**
 * Reads the desktop's settings-transfer QR code. Frames are decoded on the
 * phone and dropped; the only thing that leaves is the code, as [RESULT]
 * ("!why" when the camera cannot be used).
 */
class ScanActivity : Activity() {

    private lateinit var preview: TextureView
    private lateinit var worker: HandlerThread
    private lateinit var handler: Handler
    private var camera: CameraDevice? = null
    private var reader: ImageReader? = null
    private var opening = false
    private var done = false
    private var size = Size(1280, 720)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        preview = TextureView(this)
        val hint = TextView(this).apply {
            text = "Bilgisayardaki QR kodu çerçeveye getir"
            textSize = 16f
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            setBackgroundColor(0xB305060F.toInt())
            val pad = (20 * resources.displayMetrics.density).toInt()
            setPadding(pad, pad, pad, pad)
            // Android 15 draws the window under the navigation bar.
            @Suppress("DEPRECATION")
            setOnApplyWindowInsetsListener { v, insets ->
                v.setPadding(pad, pad, pad, pad + insets.systemWindowInsetBottom)
                insets
            }
        }
        setContentView(FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
            addView(preview, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(hint, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM))
        })
        preview.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) = open()
            override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) = fit()
            override fun onSurfaceTextureDestroyed(t: SurfaceTexture) = true
            override fun onSurfaceTextureUpdated(t: SurfaceTexture) {}
        }
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
        }
    }

    override fun onResume() {
        super.onResume()
        worker = HandlerThread("scan").apply { start() }
        handler = Handler(worker.looper)
        open()
    }

    override fun onPause() {
        close()
        worker.quitSafely()
        super.onPause()
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        if (results.isEmpty()) return // the question was interrupted
        if (results[0] == PackageManager.PERMISSION_GRANTED) open()
        else finishWith("!Kamera izni verilmedi; kodu yapıştırabilirsin.")
    }

    /** Runs once the surface, the permission and the activity are all ready. */
    private fun open() {
        if (done || opening || camera != null || !preview.isAvailable || !this::worker.isInitialized || !worker.isAlive) return
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) return
        val cameras = getSystemService(CameraManager::class.java)
        try {
            val ids = cameras.cameraIdList
            val id = ids.firstOrNull {
                cameras.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_BACK
            } ?: ids.firstOrNull() ?: return fail()
            val sizes = cameras.getCameraCharacteristics(id)
                .get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
                ?.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
            // Enough pixels for a dense code, few enough to decode every frame.
            size = sizes.filter { it.width <= 1920 && it.height <= 1080 }.maxByOrNull { it.width * it.height } ?: sizes.firstOrNull() ?: return fail()
            opening = true
            cameras.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(c: CameraDevice) {
                    runOnUiThread {
                        opening = false
                        if (done || isFinishing || !preview.isAvailable || !worker.isAlive) return@runOnUiThread c.close()
                        camera = c
                        try { start(c) } catch (_: Exception) { fail() }
                    }
                }
                override fun onDisconnected(c: CameraDevice) = lost(c)
                override fun onError(c: CameraDevice, error: Int) {
                    lost(c)
                    fail()
                }
                private fun lost(c: CameraDevice) {
                    c.close()
                    runOnUiThread { opening = false; if (camera === c) camera = null }
                }
            }, handler)
        } catch (_: Exception) {
            fail()
        }
    }

    @Suppress("DEPRECATION") // SessionConfiguration needs API 28; minSdk is 26
    private fun start(c: CameraDevice) {
        val texture = preview.surfaceTexture ?: return fail()
        texture.setDefaultBufferSize(size.width, size.height)
        fit()
        val show = Surface(texture)
        val read = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2)
        reader = read
        read.setOnImageAvailableListener({ r ->
            val code = try { r.acquireLatestImage()?.use(::decode) } catch (_: IllegalStateException) { null }
            if (code != null && code.startsWith("GSB1.")) runOnUiThread { finishWith(code) }
        }, handler)
        c.createCaptureSession(listOf(show, read.surface), object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(session: CameraCaptureSession) {
                val request = c.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                    addTarget(show)
                    addTarget(read.surface)
                    set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                }
                // The camera may have been closed in the meantime.
                runCatching { session.setRepeatingRequest(request.build(), null, handler) }
            }
            override fun onConfigureFailed(session: CameraCaptureSession) = fail()
        }, handler)
    }

    private val qr = QRCodeReader()

    /** The luminance plane is all a QR code needs; it reads at any rotation. */
    private fun decode(image: Image): String? {
        val y = image.planes[0]
        val bytes = ByteArray(y.buffer.remaining()).also { y.buffer.get(it) }
        // The last row may come without its padding.
        if (bytes.size < y.rowStride * (image.height - 1) + image.width) return null
        val padded = if (bytes.size < y.rowStride * image.height) bytes.copyOf(y.rowStride * image.height) else bytes
        val source = PlanarYUVLuminanceSource(padded, y.rowStride, image.height, 0, 0, image.width, image.height, false)
        return try {
            qr.decode(BinaryBitmap(HybridBinarizer(source)), HINTS).text
        } catch (_: com.google.zxing.ReaderException) {
            null
        } finally {
            qr.reset()
        }
    }

    /** TextureView stretches the frame over the view: undo that, then cover it. */
    private fun fit() {
        val (w, h) = preview.width.toFloat() to preview.height.toFloat()
        if (w == 0f || h == 0f) return
        @Suppress("DEPRECATION")
        val rotation = windowManager.defaultDisplay.rotation
        val view = RectF(0f, 0f, w, h)
        val m = Matrix()
        if (rotation == Surface.ROTATION_90 || rotation == Surface.ROTATION_270) {
            val buffer = RectF(0f, 0f, size.height.toFloat(), size.width.toFloat())
            buffer.offset(view.centerX() - buffer.centerX(), view.centerY() - buffer.centerY())
            m.setRectToRect(view, buffer, Matrix.ScaleToFit.FILL)
            val scale = maxOf(h / size.height, w / size.width)
            m.postScale(scale, scale, view.centerX(), view.centerY())
            m.postRotate(90f * (rotation - 2), view.centerX(), view.centerY())
        } else {
            val scale = maxOf(w / size.height, h / size.width)
            m.setScale(size.height * scale / w, size.width * scale / h, view.centerX(), view.centerY())
            if (rotation == Surface.ROTATION_180) m.postRotate(180f, view.centerX(), view.centerY())
        }
        preview.setTransform(m)
    }

    private fun close() {
        camera?.close()
        camera = null
        reader?.close()
        reader = null
    }

    private fun fail() = runOnUiThread { finishWith("!Kamera açılamadı; kodu yapıştırabilirsin.") }

    private fun finishWith(result: String) {
        if (done) return
        done = true
        setResult(RESULT_OK, Intent().putExtra(RESULT, result))
        finish()
    }

    companion object {
        const val RESULT = "code"
        private val HINTS = mapOf(DecodeHintType.TRY_HARDER to true, DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE))
    }
}
