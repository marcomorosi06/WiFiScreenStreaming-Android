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
package com.cuscus.wifiscreenstreaming.core

import kotlin.math.abs
import kotlin.math.roundToInt

/*
 * Module: core/mosaic (shared with Android byte for byte, but the package)
 *
 * The receiving side of One each, a convention of these two apps and not
 * of the protocol (DEVIATIONS.md): a PC that gives every device a screen
 * of its own sends them all in one picture, cells of one size, exactly
 * 16:9, in one row, at most MAX_CELLS. The picture says nothing more, so a
 * receiver recognises the row by its shape alone; a single screen that
 * happens to have that shape (a 32:9 monitor) looks the same, which is why
 * the person can always go back to the whole picture.
 *
 * Which cell is this device's: when its session began, the PC added its
 * cell at the end of the row, and a cell never moves while its device
 * watches. So the receiver takes the last cell of the first picture that
 * stays the same for SETTLE_MS, and keeps that index for the session.
 */
object MosaicView {
    const val MAX_CELLS = 4

    /** How long the shape of the picture must stay the same before the own cell is taken. */
    const val SETTLE_MS = 1_200L

    private const val CELL_ASPECT = 16.0 / 9.0
    private const val TOLERANCE = 0.04

    /** The number of cells of a picture of [width] x [height]: 1 when it is not a row of 16:9 cells. */
    fun cellsOf(width: Int, height: Int): Int {
        if (width <= 0 || height <= 0) return 1
        val ratio = width.toDouble() / height / CELL_ASPECT
        val k = ratio.roundToInt()
        if (k < 2 || k > MAX_CELLS) return 1
        return if (abs(ratio - k) <= TOLERANCE * k) k else 1
    }

    /** The cell this device takes when the row has [cells] cells at the start of its session. */
    fun ownCell(cells: Int): Int = (cells - 1).coerceAtLeast(0)

    /**
     * The part of the picture shown for [cell] of [cells], as fractions
     * left, top, right, bottom; the whole picture when there is no cell.
     */
    fun crop(cells: Int, cell: Int): FloatArray {
        if (cells < 2 || cell !in 0 until cells) return floatArrayOf(0f, 0f, 1f, 1f)
        return floatArrayOf(cell.toFloat() / cells, 0f, (cell + 1).toFloat() / cells, 1f)
    }

    /**
     * What is kept per paired PC: the largest row seen (so that the next
     * session can ask for a picture wide enough), and the rows for which
     * the person chose the whole picture. Text "max;w2,w3", at most a few
     * characters, nothing that names the PC.
     */
    class Memory(val largest: Int, val whole: Set<Int>) {
        fun format(): String = "$largest;" + whole.sorted().joinToString(",")

        fun seen(cells: Int): Memory = if (cells > largest) Memory(cells.coerceAtMost(MAX_CELLS), whole) else this

        fun wholeFor(cells: Int, on: Boolean): Memory = Memory(largest, if (on) whole + cells else whole - cells)

        companion object {
            val EMPTY = Memory(1, emptySet())

            fun parse(text: String?): Memory {
                if (text.isNullOrBlank()) return EMPTY
                val parts = text.split(';')
                val largest = parts[0].trim().toIntOrNull()?.coerceIn(1, MAX_CELLS) ?: 1
                val whole = parts.getOrNull(1)?.split(',')?.mapNotNull { it.trim().toIntOrNull()?.takeIf { n -> n in 2..MAX_CELLS } }?.toSet() ?: emptySet()
                return Memory(largest, whole)
            }
        }
    }
}
