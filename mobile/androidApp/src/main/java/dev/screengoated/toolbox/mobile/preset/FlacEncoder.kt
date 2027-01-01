package dev.screengoated.toolbox.mobile.preset

import kotlin.math.abs

/**
 * A small lossless FLAC writer, so a recording uploads in about half the bytes of its WAV file.
 * It covers mono 16-bit PCM and the format's fixed predictors, and writes the same bytes as
 * Windows (src/api/audio/flac.rs).
 */
internal object FlacEncoder {
    private const val BLOCK_SIZE = 4096
    private const val MAX_ORDER = 4
    private const val MAX_PARTITION_ORDER = 6
    private const val MAX_RICE_PARAMETER = 14

    fun encode(samples: ShortArray, sampleRate: Int): ByteArray {
        require(samples.isNotEmpty() && sampleRate in 1 until (1 shl 20))
        val out = Bits(samples.size + 1024)
        streamInfo(out, samples.size, sampleRate)
        for (index in 0..(samples.size - 1) / BLOCK_SIZE) {
            val start = index * BLOCK_SIZE
            frame(out, index, IntArray(minOf(BLOCK_SIZE, samples.size - start)) { samples[start + it].toInt() })
        }
        return out.toByteArray()
    }

    private fun streamInfo(out: Bits, frames: Int, sampleRate: Int) {
        "fLaC".forEach { out.write(it.code, 8) }
        out.write(0x80, 8) // The last metadata block, of type STREAMINFO.
        out.write(34, 24)
        out.write(BLOCK_SIZE, 16)
        out.write(BLOCK_SIZE, 16)
        out.write(0, 24) // Smallest and largest frame: unknown.
        out.write(0, 24)
        out.write(sampleRate, 20)
        out.write(0, 3) // One channel.
        out.write(16 - 1, 5)
        out.write(0, 4)
        out.write(frames, 32)
        repeat(4) { out.write(0, 32) } // No checksum of the whole sound; every frame has its own.
    }

    private fun frame(out: Bits, index: Int, block: IntArray) {
        val start = out.size
        out.write(0xfff8, 16) // Frame sync, with a fixed block size.
        out.write(0b0111_0000, 8) // The length follows; the sample rate is in STREAMINFO.
        out.write(0b1000, 8) // One channel of 16 bits.
        writeFrameNumber(out, index)
        out.write(block.size - 1, 16)
        out.write(out.crc8(start), 8)
        subframe(out, block)
        out.align()
        out.write(out.crc16(start), 16)
    }

    /** The number is stored the way UTF-8 stores a character, extended to 31 bits. */
    private fun writeFrameNumber(out: Bits, index: Int) {
        if (index < 0x80) {
            out.write(index, 8)
            return
        }
        val bits = 32 - index.countLeadingZeroBits()
        val following = (2..6).first { bits <= it * 5 + 1 } - 1
        val lead = (0xff00 shr (following + 1)) and 0xff
        out.write(lead or (index shr (following * 6)), 8)
        for (part in following - 1 downTo 0) out.write(0x80 or ((index shr (part * 6)) and 0x3f), 8)
    }

    private fun subframe(out: Bits, samples: IntArray) {
        if (samples.all { it == samples[0] }) {
            out.write(0, 8) // One constant value.
            out.write(samples[0] and 0xffff, 16)
            return
        }
        val prediction = bestPrediction(samples)
        val plan = bestPlan(prediction, samples.size)
        if (plan.bits >= samples.size * 16) {
            out.write(0b10, 8) // Stored as it is.
            samples.forEach { out.write(it and 0xffff, 16) }
            return
        }
        out.write((0b001000 or prediction.order) shl 1, 8)
        for (at in 0 until prediction.order) out.write(samples[at] and 0xffff, 16)
        writeResidual(out, prediction, plan)
    }

    /** What is left of a block after predicting each sample from the ones before it. */
    private class Prediction(val order: Int, val residual: IntArray)

    private fun bestPrediction(samples: IntArray): Prediction {
        val difference = samples.copyOf()
        var bestOrder = 0
        var best = difference.copyOf()
        var bestSize = difference.sumOf { abs(it).toLong() }
        for (order in 1..minOf(MAX_ORDER, samples.size - 1)) {
            for (at in samples.size - 1 downTo order) difference[at] -= difference[at - 1]
            var size = 0L
            for (at in order until samples.size) size += abs(difference[at])
            if (size < bestSize) {
                bestOrder = order
                best = difference.copyOfRange(order, samples.size)
                bestSize = size
            }
        }
        // Interleaves negative and positive numbers, so small ones stay small.
        for (at in best.indices) best[at] = (best[at] shl 1) xor (best[at] shr 31)
        return Prediction(bestOrder, best)
    }

    /** How the prediction errors are split and written. */
    private class RicePlan(val split: Int, val partitionSize: Int, val parameters: IntArray, val bits: Int)

    private fun bestPlan(prediction: Prediction, length: Int): RicePlan =
        (0..MAX_PARTITION_ORDER)
            .filter { length % (1 shl it) == 0 && length shr it > prediction.order }
            .map { ricePlan(prediction, length, it) }
            .minBy(RicePlan::bits)

    private fun ricePlan(prediction: Prediction, length: Int, split: Int): RicePlan {
        val size = length shr split
        var bits = prediction.order * 16 + 8
        val parameters = IntArray(1 shl split) { part ->
            // The first part is shorter, because the opening samples have no prediction.
            val start = maxOf(0, part * size - prediction.order)
            val end = (part + 1) * size - prediction.order
            val sum = sumOf(start, end) { prediction.residual[it] }
            val guess = minOf(MAX_RICE_PARAMETER, 63 - maxOf(1, sum / (end - start)).countLeadingZeroBits())
            var best = 0
            var bestBits = Int.MAX_VALUE
            for (parameter in maxOf(0, guess - 1)..minOf(MAX_RICE_PARAMETER, guess + 1)) {
                val quotients = sumOf(start, end) { prediction.residual[it] shr parameter }
                val needed = quotients.toInt() + (end - start) * (parameter + 1)
                if (needed < bestBits) {
                    best = parameter
                    bestBits = needed
                }
            }
            bits += 4 + bestBits
            best
        }
        return RicePlan(split, size, parameters, bits)
    }

    private inline fun sumOf(start: Int, end: Int, value: (Int) -> Int): Long {
        var sum = 0L
        for (at in start until end) sum += value(at)
        return sum
    }

    private fun writeResidual(out: Bits, prediction: Prediction, plan: RicePlan) {
        out.write(plan.split, 6)
        var at = 0
        plan.parameters.forEachIndexed { part, parameter ->
            out.write(parameter, 4)
            val end = (part + 1) * plan.partitionSize - prediction.order
            while (at < end) {
                val value = prediction.residual[at++]
                out.writeZeros(value shr parameter)
                out.write((1 shl parameter) or (value and ((1 shl parameter) - 1)), parameter + 1)
            }
        }
    }

    private class Bits(capacity: Int) {
        private var bytes = ByteArray(capacity)
        private var pending = 0L
        private var count = 0
        var size = 0
            private set

        fun write(value: Int, bits: Int) {
            pending = (pending shl bits) or (value.toLong() and 0xffffffffL)
            count += bits
            while (count >= 8) {
                count -= 8
                if (size == bytes.size) bytes = bytes.copyOf(size * 2)
                bytes[size++] = (pending shr count).toByte()
            }
        }

        fun writeZeros(bits: Int) {
            repeat(bits / 32) { write(0, 32) }
            write(0, bits % 32)
        }

        fun align() = write(0, (8 - count) % 8)

        fun crc8(start: Int): Int = crc(start, 8, 0x07)

        fun crc16(start: Int): Int = crc(start, 16, 0x8005)

        private fun crc(start: Int, width: Int, polynomial: Int): Int {
            val top = 1 shl (width - 1)
            val mask = (1 shl width) - 1
            var crc = 0
            for (at in start until size) {
                crc = crc xor ((bytes[at].toInt() and 0xff) shl (width - 8))
                repeat(8) { crc = ((crc shl 1) xor if (crc and top != 0) polynomial else 0) and mask }
            }
            return crc
        }

        fun toByteArray(): ByteArray = bytes.copyOf(size)
    }
}
