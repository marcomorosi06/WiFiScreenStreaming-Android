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

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.graphics.shapes.RoundedPolygon
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

/*
 * Module: ui/blocks (Android)
 *
 * The pieces the screens are built from, so every card, button and code
 * looks and moves the same way: a press makes things shrink a little and
 * spring back (fast spatial spring), colours change with effects springs,
 * and every button that commits to something says so with a haptic.
 */

/** A scale that dips while the element is held and springs back when let go. */
@Composable
fun rememberPressScale(interaction: MutableInteractionSource, pressed: Float = 0.96f): State<Float> {
    val down by interaction.collectIsPressedAsState()
    return animateFloatAsState(
        targetValue = if (down) pressed else 1f,
        animationSpec = Motion.fastSpatial(),
        label = "press"
    )
}

/** A rounded card of the home screen and of the settings. */
@Composable
fun Panel(
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.surfaceContainerLow,
    corner: Dp = 28.dp,
    content: @Composable () -> Unit
) {
    val shown by animateColorAsState(color, Motion.defaultEffects(), label = "panel")
    Surface(
        shape = RoundedCornerShape(corner),
        color = shown,
        modifier = modifier.fillMaxWidth()
    ) {
        content()
    }
}

/** An icon sitting on an expressive shape, as the lead of a row or a section. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ShapeIcon(
    icon: ImageVector,
    container: Color,
    content: Color,
    modifier: Modifier = Modifier,
    shape: RoundedPolygon = MaterialShapes.Cookie4Sided,
    size: Dp = 44.dp,
    iconSize: Dp = 22.dp
) {
    val back by animateColorAsState(container, Motion.defaultEffects(), label = "iconBack")
    val front by animateColorAsState(content, Motion.defaultEffects(), label = "iconFront")
    Box(
        modifier = modifier
            .size(size)
            .background(back, PolygonShape(shape)),
        contentAlignment = Alignment.Center
    ) {
        Icon(icon, contentDescription = null, tint = front, modifier = Modifier.size(iconSize))
    }
}

/** A small capital label above a group. */
@Composable
fun Overline(text: String, modifier: Modifier = Modifier, color: Color = MaterialTheme.colorScheme.primary) {
    Text(
        text = text.uppercase(),
        style = MaterialTheme.typography.labelMedium,
        fontWeight = FontWeight.Black,
        letterSpacing = 1.6.sp,
        color = color,
        modifier = modifier
    )
}

/**
 * The large button of a screen: its corners tighten while it is held, as
 * the expressive buttons do, and it can carry a note under its label.
 */
@Composable
fun BigButton(
    text: String,
    icon: ImageVector,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    container: Color = MaterialTheme.colorScheme.primary,
    content: Color = MaterialTheme.colorScheme.onPrimary,
    enabled: Boolean = true
) {
    val interaction = remember { MutableInteractionSource() }
    val down by interaction.collectIsPressedAsState()
    val corner by animateFloatAsState(if (down) 14f else 32f, Motion.fastSpatial(), label = "corner")
    val scale by rememberPressScale(interaction, 0.97f)
    val back by animateColorAsState(
        if (enabled) container else MaterialTheme.colorScheme.surfaceContainerHighest,
        Motion.fastEffects(),
        label = "bigBack"
    )
    val front by animateColorAsState(
        if (enabled) content else MaterialTheme.colorScheme.onSurfaceVariant,
        Motion.fastEffects(),
        label = "bigFront"
    )
    Surface(
        onClick = onClick,
        enabled = enabled,
        interactionSource = interaction,
        shape = RoundedCornerShape(corner.dp),
        color = back,
        contentColor = front,
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 64.dp)
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 18.dp),
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(icon, contentDescription = null, modifier = Modifier.size(24.dp))
            Spacer(Modifier.width(12.dp))
            Text(text, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        }
    }
}

/**
 * A yes that only works once the question has been on screen for a moment,
 * so a tap meant for something else cannot answer it. The wait shows: the
 * button fills from the left, and becomes solid when it can be pressed.
 */
@Composable
fun ReadyButton(
    text: String,
    key: Any,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    /** The buttons work only after 1 s (section 40.1). */
    waitMs: Int = 1000,
    container: Color = MaterialTheme.colorScheme.primary,
    content: Color = MaterialTheme.colorScheme.onPrimary
) {
    val fill = remember(key) { Animatable(0f) }
    var ready by remember(key) { mutableStateOf(false) }
    LaunchedEffect(key) {
        fill.animateTo(1f, tween(waitMs, easing = LinearEasing))
        ready = true
    }
    val interaction = remember { MutableInteractionSource() }
    val scale by rememberPressScale(interaction, 0.95f)
    val front by animateColorAsState(if (ready) content else MaterialTheme.colorScheme.onSurfaceVariant, Motion.fastEffects(), label = "readyFront")
    Surface(
        onClick = onClick,
        enabled = ready,
        interactionSource = interaction,
        shape = RoundedCornerShape(32.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
        contentColor = front,
        modifier = modifier
            .heightIn(min = 64.dp)
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
    ) {
        Box(contentAlignment = Alignment.Center) {
            // The filling part: drawn behind the label, as wide as the time already waited.
            Box(
                modifier = Modifier
                    .matchParentSize()
                    .graphicsLayer {
                        scaleX = fill.value
                        transformOrigin = TransformOrigin(0f, 0.5f)
                    }
                    .background(container)
            )
            Text(
                text = text,
                style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(horizontal = 18.dp, vertical = 14.dp)
            )
        }
    }
}

/**
 * A code or a PIN, one tile per digit, in groups. The tiles come in one
 * after the other with a small spring, so the eye reads them in order.
 */
@Composable
fun CodeTiles(
    code: String,
    group: Int,
    container: Color,
    content: Color,
    modifier: Modifier = Modifier,
    tile: Dp = 36.dp
) {
    val digits = code.filter { it.isLetterOrDigit() }
    val groups = digits.chunked(group.coerceAtLeast(1))
    Row(
        modifier = modifier,
        horizontalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically
    ) {
        var index = 0
        for (part in groups) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                for (char in part) {
                    CodeTile(char, index, digits, container, content, tile)
                    index++
                }
            }
        }
    }
}

@Composable
private fun CodeTile(char: Char, index: Int, code: String, container: Color, content: Color, tile: Dp) {
    val appear = remember(code) { Animatable(0f) }
    val spring = Motion.fastSpatial<Float>()
    LaunchedEffect(code) {
        delay(45L * index)
        appear.animateTo(1f, spring)
    }
    Box(
        modifier = Modifier
            .width(tile)
            .height(tile * 1.32f)
            .graphicsLayer {
                val v = appear.value
                scaleX = 0.6f + 0.4f * v
                scaleY = 0.6f + 0.4f * v
                alpha = v.coerceIn(0f, 1f)
                translationY = (1f - v) * 18f
            }
            .clip(RoundedCornerShape(12.dp))
            .background(container),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = char.toString(),
            color = content,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = (tile.value * 0.62f).sp
        )
    }
}

/** A row of the home and settings: lead icon, title, detail and an optional end. */
@Composable
fun InfoRow(
    icon: ImageVector,
    title: String,
    detail: String? = null,
    modifier: Modifier = Modifier,
    container: Color = MaterialTheme.colorScheme.secondaryContainer,
    content: Color = MaterialTheme.colorScheme.onSecondaryContainer,
    end: (@Composable () -> Unit)? = null
) {
    Row(modifier = modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        ShapeIcon(icon, container, content, size = 40.dp, iconSize = 20.dp)
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(start = 14.dp)
        ) {
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            if (detail != null) {
                Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (end != null) end()
    }
}

/**
 * A switch as a tile: the whole tile is the target, its colour and corners
 * change with it, and the icon turns a little when it goes on.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ToggleTile(
    icon: ImageVector,
    title: String,
    detail: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true
) {
    val touch = rememberAppHaptics()
    val interaction = remember { MutableInteractionSource() }
    val scale by rememberPressScale(interaction, 0.95f)
    val corner by animateFloatAsState(if (checked) 30f else 18f, Motion.fastSpatial(), label = "tileCorner")
    val turn by animateFloatAsState(if (checked) 45f else 0f, Motion.fastSpatial(), label = "tileTurn")
    val scheme = MaterialTheme.colorScheme
    val back by animateColorAsState(
        when {
            !enabled -> scheme.surfaceContainer
            checked -> scheme.primaryContainer
            else -> scheme.surfaceContainerHigh
        },
        Motion.fastEffects(),
        label = "tileBack"
    )
    val front by animateColorAsState(
        when {
            !enabled -> scheme.onSurfaceVariant.copy(alpha = 0.6f)
            checked -> scheme.onPrimaryContainer
            else -> scheme.onSurface
        },
        Motion.fastEffects(),
        label = "tileFront"
    )
    Surface(
        checked = checked,
        onCheckedChange = { on ->
            touch.toggle(on)
            onChange(on)
        },
        enabled = enabled,
        interactionSource = interaction,
        shape = RoundedCornerShape(corner.dp),
        color = back,
        contentColor = front,
        modifier = modifier
            .semantics { role = Role.Switch }
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(
                modifier = Modifier
                    .size(40.dp)
                    .graphicsLayer { rotationZ = turn }
                    .background(
                        if (checked) scheme.primary else scheme.surfaceContainerHighest,
                        PolygonShape(MaterialShapes.Cookie4Sided)
                    ),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    icon,
                    contentDescription = null,
                    tint = if (checked) scheme.onPrimary else scheme.onSurfaceVariant,
                    modifier = Modifier
                        .size(20.dp)
                        .graphicsLayer { rotationZ = -turn }
                )
            }
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = front.copy(alpha = 0.8f))
        }
    }
}

/** One value of a choice: what is stored, what is shown, and why one would pick it. */
data class Option<T>(
    val value: T,
    val label: String,
    val icon: ImageVector? = null,
    val detail: String? = null,
    /** Shown in the error colours when chosen: a choice that lowers protection. */
    val risky: Boolean = false
)

/**
 * A few values in a column of connected rows: the outer corners are large,
 * the inner ones small, and the chosen row fills with colour and rounds
 * its corners fully, as the expressive lists do.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun <T> ChoiceList(
    options: List<Option<T>>,
    selected: T,
    onChange: (T) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true
) {
    val touch = rememberAppHaptics()
    Column(modifier = modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        options.forEachIndexed { index, option ->
            val chosen = option.value == selected
            val first = index == 0
            val last = index == options.lastIndex
            val outer = 24f
            val inner = 6f
            val top by animateFloatAsState(if (chosen || first) outer else inner, Motion.fastSpatial(), label = "choiceTop")
            val bottom by animateFloatAsState(if (chosen || last) outer else inner, Motion.fastSpatial(), label = "choiceBottom")
            val scheme = MaterialTheme.colorScheme
            val back by animateColorAsState(
                when {
                    chosen && option.risky -> scheme.errorContainer
                    chosen -> scheme.primaryContainer
                    else -> scheme.surfaceContainerHigh
                },
                Motion.fastEffects(),
                label = "choiceBack"
            )
            val front by animateColorAsState(
                when {
                    chosen && option.risky -> scheme.onErrorContainer
                    chosen -> scheme.onPrimaryContainer
                    else -> scheme.onSurface
                },
                Motion.fastEffects(),
                label = "choiceFront"
            )
            val mark by animateFloatAsState(if (chosen) 1f else 0f, Motion.fastSpatial(), label = "choiceMark")
            val interaction = remember { MutableInteractionSource() }
            val scale by rememberPressScale(interaction, 0.97f)
            Surface(
                selected = chosen,
                onClick = {
                    if (!chosen) touch.segment()
                    onChange(option.value)
                },
                enabled = enabled,
                interactionSource = interaction,
                shape = RoundedCornerShape(topStart = top.dp, topEnd = top.dp, bottomStart = bottom.dp, bottomEnd = bottom.dp),
                color = back,
                contentColor = front,
                modifier = Modifier
                    .fillMaxWidth()
                    .semantics { role = Role.RadioButton }
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        alpha = if (enabled) 1f else 0.55f
                    }
            ) {
                Row(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (option.icon != null) {
                        Icon(option.icon, contentDescription = null, modifier = Modifier.size(22.dp))
                        Spacer(Modifier.width(14.dp))
                    }
                    Column(Modifier.weight(1f)) {
                        Text(option.label, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        if (option.detail != null) {
                            Text(option.detail, style = MaterialTheme.typography.bodySmall, color = front.copy(alpha = 0.78f))
                        }
                    }
                    // The mark of the chosen row: a cookie that pops in and turns.
                    Box(
                        modifier = Modifier
                            .size(26.dp)
                            .graphicsLayer {
                                scaleX = 0.4f + 0.6f * mark
                                scaleY = 0.4f + 0.6f * mark
                                rotationZ = 90f * mark
                                alpha = mark.coerceIn(0f, 1f)
                            }
                            .background(if (option.risky) scheme.error else scheme.primary, PolygonShape(MaterialShapes.Cookie9Sided)),
                        contentAlignment = Alignment.Center
                    ) {
                        Icon(
                            Icons.Rounded.Check,
                            contentDescription = null,
                            tint = if (option.risky) scheme.onError else scheme.onPrimary,
                            modifier = Modifier
                                .size(16.dp)
                                .graphicsLayer { rotationZ = -90f * mark }
                        )
                    }
                }
            }
        }
    }
}

/**
 * A few short values side by side, as a connected button group: the chosen
 * one becomes a full pill, the others keep their inner corners small.
 */
@Composable
fun <T> SegmentedChoice(
    options: List<Option<T>>,
    selected: T,
    onChange: (T) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true
) {
    val touch = rememberAppHaptics()
    Row(modifier = modifier.fillMaxWidth().selectableGroup(), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        options.forEachIndexed { index, option ->
            val chosen = option.value == selected
            val outer = 50f
            val inner = 10f
            val start by animateFloatAsState(if (chosen || index == 0) outer else inner, Motion.fastSpatial(), label = "segStart")
            val end by animateFloatAsState(if (chosen || index == options.lastIndex) outer else inner, Motion.fastSpatial(), label = "segEnd")
            val scheme = MaterialTheme.colorScheme
            val back by animateColorAsState(if (chosen) scheme.primary else scheme.surfaceContainerHighest, Motion.fastEffects(), label = "segBack")
            val front by animateColorAsState(if (chosen) scheme.onPrimary else scheme.onSurfaceVariant, Motion.fastEffects(), label = "segFront")
            val interaction = remember { MutableInteractionSource() }
            val scale by rememberPressScale(interaction, 0.94f)
            Surface(
                selected = chosen,
                onClick = {
                    if (!chosen) touch.segment()
                    onChange(option.value)
                },
                enabled = enabled,
                interactionSource = interaction,
                shape = RoundedCornerShape(
                    topStartPercent = start.roundToInt(),
                    bottomStartPercent = start.roundToInt(),
                    topEndPercent = end.roundToInt(),
                    bottomEndPercent = end.roundToInt()
                ),
                color = back,
                contentColor = front,
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 48.dp)
                    .semantics { role = Role.RadioButton }
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        alpha = if (enabled) 1f else 0.55f
                    }
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 12.dp),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    if (option.icon != null) {
                        Icon(option.icon, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                    }
                    Text(option.label, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, maxLines = 1)
                }
            }
        }
    }
}

/** The title of a section of a list, with a number or a word at its end. */
@Composable
fun SectionTitle(text: String, trailing: String? = null) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = 6.dp, end = 6.dp, top = 10.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = text.uppercase(),
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.Bold,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f)
        )
        trailing?.let {
            Text(
                text = it,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary
            )
        }
    }
    Box(modifier = Modifier.height(2.dp))
}
