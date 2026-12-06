/*
 * Copyright (c) 2026 Marco Morosi
 *
 * Licensed under the EUPL, Version 1.2 or - as soon they will be approved by
 * the European Commission - subsequent versions of the EUPL (the "Licence");
 * You may not use this work except in compliance with the Licence.
 * You may obtain a copy of the Licence at:
 *
 * https://joinup.ec.europa.eu/software/page/eupl
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the Licence is distributed on an "AS IS" basis,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the Licence for the specific language governing permissions and
 * limitations under the Licence.
 */
package com.cuscus.wifiscreenstreaming.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.FlashlightOff
import androidx.compose.material.icons.rounded.FlashlightOn
import androidx.compose.material.icons.rounded.NoPhotography
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.EncodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.BitMatrix
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.delay as wait

/*
 * Module: ui/qr (Android)
 *
 * The code of a pairing window as a QR code, and a scanner that reads one.
 * Both with ZXing core (Apache-2.0, no network, no Google service), the
 * camera with CameraX (Apache-2.0).
 *
 * The scanner uses the camera only while it is open: frames are looked at
 * in memory, one at a time, the bytes wiped after each look, and nothing is
 * kept or saved. The camera permission is asked the first time it opens;
 * the code can always be typed instead. The text read goes to pairing as it
 * is: the host checks it like a typed code.
 */

/** The modules of a QR code for [text], or null when it cannot be made. Quartile correction: the rounded modules stay readable. */
private fun qrMatrix(text: String): BitMatrix? = runCatching {
    QRCodeWriter().encode(
        text, BarcodeFormat.QR_CODE, 0, 0,
        mapOf(EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.Q, EncodeHintType.MARGIN to 0)
    )
}.getOrNull()

/**
 * A QR code in a light card (it must be dark on light to be read), drawn
 * in Material shapes: rounded modules, the three finder eyes as soft
 * squares. It grows in with a spring when it first shows.
 */
@Composable
fun QrImage(text: String, modifier: Modifier = Modifier, ink: Color = Color(0xFF1A1C1E), eye: Color = ink) {
    val matrix = remember(text) { qrMatrix(text) } ?: return
    var shown by remember(text) { mutableStateOf(false) }
    LaunchedEffect(text) { shown = true }
    val grow by animateFloatAsState(if (shown) 1f else 0.85f, Motion.defaultSpatial(), label = "qrGrow")
    val fade by animateFloatAsState(if (shown) 1f else 0f, Motion.defaultEffects(), label = "qrFade")
    Surface(
        shape = RoundedCornerShape(28.dp),
        color = Color.White,
        modifier = modifier
            .aspectRatio(1f)
            .graphicsLayer {
                scaleX = grow
                scaleY = grow
                alpha = fade
            }
    ) {
        Canvas(Modifier.fillMaxSize().padding(18.dp)) {
            val n = matrix.width
            val cell = size.minDimension / n
            fun inEye(x: Int, y: Int) = (x < 7 && y < 7) || (x >= n - 7 && y < 7) || (x < 7 && y >= n - 7)
            for (y in 0 until n) {
                for (x in 0 until n) {
                    if (!matrix.get(x, y) || inEye(x, y)) continue
                    drawRoundRect(ink, Offset(x * cell + cell * 0.06f, y * cell + cell * 0.06f), Size(cell * 0.88f, cell * 0.88f), CornerRadius(cell * 0.32f, cell * 0.32f))
                }
            }
            // The three eyes: a ring and a dot, both soft squares.
            for ((ex, ey) in listOf(0 to 0, n - 7 to 0, 0 to n - 7)) {
                val o = Offset(ex * cell, ey * cell)
                drawRoundRect(eye, o + Offset(cell * 0.5f, cell * 0.5f), Size(cell * 6f, cell * 6f), CornerRadius(cell * 1.8f, cell * 1.8f), style = Stroke(cell))
                drawRoundRect(eye, o + Offset(cell * 2f, cell * 2f), Size(cell * 3f, cell * 3f), CornerRadius(cell * 1f, cell * 1f))
            }
        }
    }
}

/** The text of the first QR code in the brightness plane of a frame, or null. The copy is wiped. */
private fun decode(image: ImageProxy, reader: QRCodeReader): String? {
    val plane = image.planes.firstOrNull() ?: return null
    val buffer = plane.buffer
    val stride = plane.rowStride
    val w = image.width
    val h = image.height
    val bytes = ByteArray(stride * h)
    val n = minOf(bytes.size, buffer.remaining())
    buffer.get(bytes, 0, n)
    return try {
        val source = PlanarYUVLuminanceSource(bytes, stride, h, 0, 0, w, h, false)
        reader.decode(BinaryBitmap(HybridBinarizer(source)), mapOf(DecodeHintType.TRY_HARDER to true)).text
    } catch (e: Exception) {
        // NotFound, Checksum, Format: no readable code in this frame.
        null
    } finally {
        reader.reset()
        bytes.fill(0)
    }
}

/**
 * The scanner, over the whole screen: the camera, a window that breathes
 * where the code goes, a pill with the torch and the way out. When a code
 * is read the window turns into a check, the phone confirms with a tap of
 * the feel, and [onCode] gets the text.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun QrScanner(onCode: (String) -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val touch = rememberAppHaptics()
    var allowed by remember {
        mutableStateOf(ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
    }
    var refused by remember { mutableStateOf(false) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { yes ->
        allowed = yes
        refused = !yes
        if (yes) touch.confirm() else touch.reject()
    }
    LaunchedEffect(Unit) { if (!allowed) ask.launch(Manifest.permission.CAMERA) }

    var found by remember { mutableStateOf<String?>(null) }
    var torch by remember { mutableStateOf(false) }
    var camera by remember { mutableStateOf<Camera?>(null) }
    val preview = remember { PreviewView(context).apply { scaleType = PreviewView.ScaleType.FILL_CENTER } }

    DisposableEffect(allowed) {
        if (!allowed) return@DisposableEffect onDispose { }
        val done = AtomicBoolean(false)
        val main = Handler(Looper.getMainLooper())
        val looks = Executors.newSingleThreadExecutor()
        val reader = QRCodeReader()
        val future = ProcessCameraProvider.getInstance(context)
        var provider: ProcessCameraProvider? = null
        future.addListener({
            val p = runCatching { future.get() }.getOrNull() ?: return@addListener
            provider = p
            val shown = Preview.Builder().build().also { it.setSurfaceProvider(preview.surfaceProvider) }
            val analysis = ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
            analysis.setAnalyzer(looks) { image ->
                val text = if (done.get()) null else decode(image, reader)
                image.close()
                if (text != null && done.compareAndSet(false, true)) main.post { found = text }
            }
            runCatching {
                p.unbindAll()
                camera = p.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, shown, analysis)
            }
        }, ContextCompat.getMainExecutor(context))
        onDispose {
            runCatching { provider?.unbindAll() }
            camera = null
            looks.shutdown()
        }
    }

    // Read: the feel, the check, then the code goes on.
    LaunchedEffect(found) {
        val text = found ?: return@LaunchedEffect
        touch.success()
        wait(450)
        onCode(text)
    }

    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            if (allowed) {
                AndroidView(factory = { preview }, modifier = Modifier.fillMaxSize())
                Viewfinder(found != null)
            } else {
                NoCamera(refused) {
                    touch.tap()
                    ask.launch(Manifest.permission.CAMERA)
                }
            }

            // What to do, in a pill at the top.
            Surface(
                shape = CircleShape,
                color = MaterialTheme.colorScheme.surfaceContainerHighest.copy(alpha = 0.94f),
                modifier = Modifier.align(Alignment.TopCenter).safeDrawingPadding().padding(top = 16.dp)
            ) {
                Row(Modifier.padding(horizontal = 18.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Rounded.QrCodeScanner, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(
                        if (found != null) "Code read" else "Point at the code on the other screen",
                        style = MaterialTheme.typography.titleSmall
                    )
                }
            }

            // The torch and the way out, in a floating pill at the bottom.
            Surface(
                shape = CircleShape,
                color = MaterialTheme.colorScheme.surfaceContainerHighest.copy(alpha = 0.94f),
                shadowElevation = 6.dp,
                modifier = Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(bottom = 28.dp)
            ) {
                Row(Modifier.padding(6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (allowed && camera?.cameraInfo?.hasFlashUnit() == true) {
                        PillButton(
                            icon = if (torch) Icons.Rounded.FlashlightOn else Icons.Rounded.FlashlightOff,
                            label = if (torch) "Torch on" else "Torch off",
                            active = torch
                        ) {
                            torch = !torch
                            touch.toggle(torch)
                            runCatching { camera?.cameraControl?.enableTorch(torch) }
                        }
                    }
                    PillButton(Icons.Rounded.Close, "Close", active = false) {
                        touch.tap()
                        onClose()
                    }
                }
            }
        }
    }
}

/** A round button of the pill: filled with the accent when [active]. */
@Composable
private fun PillButton(icon: androidx.compose.ui.graphics.vector.ImageVector, label: String, active: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        onClick = onClick,
        shape = CircleShape,
        color = if (active) scheme.primary else scheme.secondaryContainer,
        contentColor = if (active) scheme.onPrimary else scheme.onSecondaryContainer,
        modifier = Modifier.size(52.dp)
    ) {
        Box(contentAlignment = Alignment.Center) { Icon(icon, contentDescription = label, modifier = Modifier.size(24.dp)) }
    }
}

/**
 * The window where the code goes: the camera around it dimmed, its frame
 * breathing slowly; when a code is read it shrinks into a check on a
 * cookie shape, with an expressive spring.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Viewfinder(read: Boolean) {
    val scheme = MaterialTheme.colorScheme
    val loop = rememberInfiniteTransition(label = "finder")
    val breathe by loop.animateFloat(0f, 1f, infiniteRepeatable(tween((1600 / Motion.ambient()).toInt()), RepeatMode.Reverse), label = "breathe")
    val shrink by animateFloatAsState(if (read) 0.4f else 1f, Motion.slowSpatial(), label = "finderShrink")
    val corner by animateFloatAsState(if (read) 0.5f else 0.12f, Motion.defaultSpatial(), label = "finderCorner")
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        val side = minOf(maxWidth, maxHeight) * 0.68f
        Canvas(Modifier.fillMaxSize()) {
            val s = side.toPx() * shrink * (1f + 0.02f * breathe)
            val o = Offset((size.width - s) / 2f, (size.height - s) / 2f)
            val r = s * corner
            val hole = Path().apply { addRoundRect(androidx.compose.ui.geometry.RoundRect(o.x, o.y, o.x + s, o.y + s, CornerRadius(r, r))) }
            clipPath(hole, ClipOp.Difference) { drawRect(Color.Black.copy(alpha = 0.55f)) }
            drawRoundRect(
                if (read) scheme.primary else Color.White.copy(alpha = 0.75f + 0.25f * breathe),
                o, Size(s, s), CornerRadius(r, r), style = Stroke(4.dp.toPx())
            )
        }
        AnimatedVisibility(visible = read, enter = scaleIn(Motion.fastSpatial()) + fadeIn(Motion.fastEffects()), exit = fadeOut()) {
            Box(
                Modifier.size(96.dp).background(scheme.primaryContainer, PolygonShape(MaterialShapes.Cookie9Sided)),
                contentAlignment = Alignment.Center
            ) {
                Icon(Icons.Rounded.Check, contentDescription = "Code read", tint = scheme.onPrimaryContainer, modifier = Modifier.size(48.dp))
            }
        }
    }
}

/** No camera: why, and the way to ask again. The code can always be typed instead. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun NoCamera(refused: Boolean, onAsk: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Column(
        Modifier.fillMaxSize().padding(36.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Box(
            Modifier.size(104.dp).background(scheme.secondaryContainer, PolygonShape(MaterialShapes.Cookie9Sided)),
            contentAlignment = Alignment.Center
        ) {
            Icon(Icons.Rounded.NoPhotography, contentDescription = null, tint = scheme.onSecondaryContainer, modifier = Modifier.size(44.dp))
        }
        Text(
            if (refused) "The camera is not allowed" else "The camera is needed to read the code",
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.SemiBold,
            color = Color.White,
            textAlign = TextAlign.Center
        )
        Text(
            "It is used only while this screen is open, and nothing it sees is kept. You can also close this and type the code.",
            style = MaterialTheme.typography.bodyMedium,
            color = Color.White.copy(alpha = 0.75f),
            textAlign = TextAlign.Center
        )
        Surface(onClick = onAsk, shape = CircleShape, color = scheme.primary, contentColor = scheme.onPrimary) {
            Text("Allow the camera", style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(horizontal = 24.dp, vertical = 14.dp))
        }
    }
}
