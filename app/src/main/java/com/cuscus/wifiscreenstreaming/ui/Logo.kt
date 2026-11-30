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

import androidx.compose.foundation.Image
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/*
 * Module: ui/logo
 *
 * The program's logo drawn in the colours of the theme, for the window
 * itself: the burst in primaryContainer, the screen and its stand in
 * primary, the waves cut back into the burst colour, the dot in
 * tertiaryContainer.
 * It follows the accent, the wallpaper colours and light or dark. The
 * launcher and installer icons keep their fixed colours (the artwork in
 * the resources); the shapes are the same, in a 512-unit square.
 */

private const val BURST =
        "M256.0 2.2 L260.4 2.4 L264.8 2.9 L269.2 3.7 L273.6 4.7 L277.9 6.1 L282.1 7.6 L286.3 9.4 L290.4 11.4 " +
        "L294.4 13.5 L298.4 15.7 L302.3 18.0 L306.1 20.3 L309.9 22.6 L313.6 24.8 L317.4 27.0 L321.1 29.0 " +
        "L324.8 31.0 L328.5 32.8 L332.3 34.4 L336.1 35.9 L340.0 37.2 L343.9 38.4 L347.9 39.4 L352.0 40.3 " +
        "L356.2 41.1 L360.4 41.9 L364.8 42.5 L369.1 43.2 L373.6 43.9 L378.0 44.7 L382.5 45.5 L386.9 46.5 " +
        "L391.3 47.6 L395.7 49.0 L399.9 50.5 L404.1 52.2 L408.1 54.2 L411.9 56.4 L415.6 58.9 L419.1 61.6 " +
        "L422.4 64.6 L425.5 67.8 L428.3 71.2 L431.0 74.8 L433.4 78.6 L435.6 82.5 L437.7 86.6 L439.6 90.7 " +
        "L441.3 94.9 L442.9 99.2 L444.4 103.4 L445.9 107.6 L447.3 111.8 L448.8 116.0 L450.2 120.0 " +
        "L451.7 124.0 L453.3 127.8 L455.1 131.6 L456.9 135.3 L458.9 138.9 L461.0 142.4 L463.2 145.8 " +
        "L465.7 149.2 L468.2 152.5 L470.9 155.8 L473.7 159.1 L476.5 162.4 L479.4 165.7 L482.4 169.1 " +
        "L485.3 172.5 L488.2 176.1 L490.9 179.7 L493.6 183.4 L496.1 187.2 L498.4 191.1 L500.4 195.1 " +
        "L502.2 199.2 L503.7 203.3 L505.0 207.6 L505.9 211.9 L506.5 216.3 L506.8 220.7 L506.8 225.2 " +
        "L506.5 229.7 L505.9 234.1 L505.1 238.6 L504.1 243.0 L502.9 247.4 L501.5 251.7 L500.0 256.0 " +
        "L498.4 260.2 L496.8 264.4 L495.2 268.5 L493.7 272.6 L492.2 276.7 L490.8 280.7 L489.5 284.7 " +
        "L488.4 288.7 L487.5 292.7 L486.7 296.7 L486.1 300.7 L485.6 304.8 L485.3 308.9 L485.1 313.1 " +
        "L485.0 317.4 L485.0 321.7 L485.1 326.0 L485.2 330.5 L485.3 334.9 L485.3 339.5 L485.2 344.0 " +
        "L485.0 348.5 L484.7 353.1 L484.1 357.6 L483.4 362.0 L482.4 366.4 L481.2 370.7 L479.6 374.9 " +
        "L477.8 379.0 L475.8 382.9 L473.4 386.6 L470.8 390.2 L467.9 393.6 L464.8 396.9 L461.5 399.9 " +
        "L458.0 402.8 L454.4 405.5 L450.7 408.1 L446.8 410.5 L442.9 412.8 L439.0 415.1 L435.1 417.2 " +
        "L431.2 419.4 L427.4 421.5 L423.7 423.7 L420.0 425.8 L416.5 428.1 L413.1 430.4 L409.8 432.9 " +
        "L406.6 435.4 L403.5 438.1 L400.5 441.0 L397.6 443.9 L394.8 447.0 L392.0 450.2 L389.2 453.5 " +
        "L386.5 456.9 L383.7 460.4 L380.9 463.8 L378.0 467.3 L375.0 470.7 L372.0 474.1 L368.8 477.4 " +
        "L365.5 480.5 L362.0 483.4 L358.5 486.1 L354.7 488.6 L350.9 490.8 L346.9 492.8 L342.8 494.5 " +
        "L338.6 495.8 L334.3 496.9 L329.9 497.7 L325.4 498.1 L320.9 498.4 L316.4 498.3 L311.9 498.1 " +
        "L307.4 497.6 L302.8 497.0 L298.4 496.3 L293.9 495.5 L289.5 494.6 L285.2 493.8 L280.9 493.0 " +
        "L276.7 492.2 L272.5 491.5 L268.3 491.0 L264.2 490.6 L260.1 490.3 L256.0 490.2 L251.9 490.3 " +
        "L247.8 490.6 L243.7 491.0 L239.5 491.5 L235.3 492.2 L231.1 493.0 L226.8 493.8 L222.5 494.6 " +
        "L218.1 495.5 L213.6 496.3 L209.2 497.0 L204.6 497.6 L200.1 498.1 L195.6 498.3 L191.1 498.4 " +
        "L186.6 498.1 L182.1 497.7 L177.7 496.9 L173.4 495.8 L169.2 494.5 L165.1 492.8 L161.1 490.8 " +
        "L157.3 488.6 L153.5 486.1 L150.0 483.4 L146.5 480.5 L143.2 477.4 L140.0 474.1 L137.0 470.7 " +
        "L134.0 467.3 L131.1 463.8 L128.3 460.4 L125.5 456.9 L122.8 453.5 L120.0 450.2 L117.2 447.0 " +
        "L114.4 443.9 L111.5 441.0 L108.5 438.1 L105.4 435.4 L102.2 432.9 L98.9 430.4 L95.5 428.1 " +
        "L92.0 425.8 L88.3 423.7 L84.6 421.5 L80.8 419.4 L76.9 417.2 L73.0 415.1 L69.1 412.8 L65.2 410.5 " +
        "L61.3 408.1 L57.6 405.5 L54.0 402.8 L50.5 399.9 L47.2 396.9 L44.1 393.6 L41.2 390.2 L38.6 386.6 " +
        "L36.2 382.9 L34.2 379.0 L32.4 374.9 L30.8 370.7 L29.6 366.4 L28.6 362.0 L27.9 357.6 L27.3 353.1 " +
        "L27.0 348.5 L26.8 344.0 L26.7 339.5 L26.7 334.9 L26.8 330.5 L26.9 326.0 L27.0 321.7 L27.0 317.4 " +
        "L26.9 313.1 L26.7 308.9 L26.4 304.8 L25.9 300.7 L25.3 296.7 L24.5 292.7 L23.6 288.7 L22.5 284.7 " +
        "L21.2 280.7 L19.8 276.7 L18.3 272.6 L16.8 268.5 L15.2 264.4 L13.6 260.2 L12.0 256.0 L10.5 251.7 " +
        "L9.1 247.4 L7.9 243.0 L6.9 238.6 L6.1 234.1 L5.5 229.7 L5.2 225.2 L5.2 220.7 L5.5 216.3 L6.1 211.9 " +
        "L7.0 207.6 L8.3 203.3 L9.8 199.2 L11.6 195.1 L13.6 191.1 L15.9 187.2 L18.4 183.4 L21.1 179.7 " +
        "L23.8 176.1 L26.7 172.5 L29.6 169.1 L32.6 165.7 L35.5 162.4 L38.3 159.1 L41.1 155.8 L43.8 152.5 " +
        "L46.3 149.2 L48.8 145.8 L51.0 142.4 L53.1 138.9 L55.1 135.3 L56.9 131.6 L58.7 127.8 L60.3 124.0 " +
        "L61.8 120.0 L63.2 116.0 L64.7 111.8 L66.1 107.6 L67.6 103.4 L69.1 99.2 L70.7 94.9 L72.4 90.7 " +
        "L74.3 86.6 L76.4 82.5 L78.6 78.6 L81.0 74.8 L83.7 71.2 L86.5 67.8 L89.6 64.6 L92.9 61.6 L96.4 58.9 " +
        "L100.1 56.4 L103.9 54.2 L107.9 52.2 L112.1 50.5 L116.3 49.0 L120.7 47.6 L125.1 46.5 L129.5 45.5 " +
        "L134.0 44.7 L138.4 43.9 L142.9 43.2 L147.2 42.5 L151.6 41.9 L155.8 41.1 L160.0 40.3 L164.1 39.4 " +
        "L168.1 38.4 L172.0 37.2 L175.9 35.9 L179.7 34.4 L183.5 32.8 L187.2 31.0 L190.9 29.0 L194.6 27.0 " +
        "L198.4 24.8 L202.1 22.6 L205.9 20.3 L209.7 18.0 L213.6 15.7 L217.6 13.5 L221.6 11.4 L225.7 9.4 " +
        "L229.9 7.6 L234.1 6.1 L238.4 4.7 L242.8 3.7 L247.2 2.9 L251.6 2.4 Z"

private const val SCREEN = "M168,128H344A68,68 0 0 1 412,196V276A68,68 0 0 1 344,344H168A68,68 0 0 1 100,276V196A68,68 0 0 1 168,128Z"
private const val STAND = "M207,362H305A15,15 0 0 1 320,377V377A15,15 0 0 1 305,392H207A15,15 0 0 1 192,377V377A15,15 0 0 1 207,362Z"
private const val WAVES = "M227.7,269.7A40,40 0 0 1 284.3,269.7M199.4,241.4A80,80 0 0 1 312.6,241.4M171.1,213.1A120,120 0 0 1 340.9,213.1"
private const val DOT = "M235,298A21,21 0 1 0 277,298A21,21 0 1 0 235,298Z"

/** The logo as a vector in these colours; the burst can be left out where a shape is drawn behind already. */
fun themedLogo(back: Color, face: Color, dot: Color, withBurst: Boolean = true): ImageVector {
    val builder = ImageVector.Builder(
        name = "logo",
        defaultWidth = 512.dp,
        defaultHeight = 512.dp,
        viewportWidth = 512f,
        viewportHeight = 512f
    )
    if (withBurst) builder.addPath(pathData = addPathNodes(BURST), fill = SolidColor(back))
    builder.addPath(pathData = addPathNodes(SCREEN), fill = SolidColor(face))
    builder.addPath(pathData = addPathNodes(STAND), fill = SolidColor(face))
    builder.addPath(
        pathData = addPathNodes(WAVES),
        stroke = SolidColor(back),
        strokeLineWidth = 26f,
        strokeLineCap = StrokeCap.Round
    )
    builder.addPath(pathData = addPathNodes(DOT), fill = SolidColor(dot))
    return builder.build()
}

/** The logo in the colours of the current theme. */
@Composable
fun ThemedLogo(modifier: Modifier = Modifier, withBurst: Boolean = true, contentDescription: String? = null) {
    val scheme = MaterialTheme.colorScheme
    // The dot in tertiaryContainer: always the opposite lightness of primary, so it stands out on the screen.
    val vector = remember(scheme.primaryContainer, scheme.primary, scheme.tertiaryContainer, withBurst) {
        themedLogo(scheme.primaryContainer, scheme.primary, scheme.tertiaryContainer, withBurst)
    }
    Image(vector, contentDescription = contentDescription, modifier = modifier)
}
